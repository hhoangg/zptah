//! Per-project git identity: a name, an email and an SSH key that git uses inside one project
//! folder, applied through an `includeIf "gitdir:<project>/"` rule in the global git config.
//!
//! The rule points at a generated file `<config dir>/git/<id>.gitconfig` (default
//! `~/.config/zptah/git/`, shared by dev and installed builds). The global `~/.gitconfig` is only
//! ever edited by `git config --global` and is backed up once before the first write. Every
//! location (home, config dir, ssh dir, global config) lives in [`Paths`], so tests point it at
//! a temp dir. Nothing here reads or logs private key contents.
use crate::store::Store;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Store setting holding the identity list (JSON array of [`Identity`]).
pub const IDENTITIES_SETTING: &str = "git-identities.v1";
/// Store setting holding the map `project path -> identity id`.
pub const LINKS_SETTING: &str = "project-git-identity.v1";
/// Host an identity uses unless it says otherwise.
pub const DEFAULT_HOST: &str = "github.com";
/// What the user runs to give `gh` the scope that uploads SSH keys.
pub const REFRESH_SCOPE_COMMAND: &str = "gh auth refresh -h github.com -s admin:public_key";
/// Page where a public key is pasted by hand.
pub const NEW_KEY_URL: &str = "https://github.com/settings/ssh/new";

/// One saved identity.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    /// Stable, file-name safe id (`[a-z0-9_-]+`); names the generated `.gitconfig`.
    pub id: String,
    pub label: String,
    pub name: String,
    pub email: String,
    /// Absolute path of the private key.
    pub key_path: String,
    #[serde(default = "default_host")]
    pub host: String,
}

fn default_host() -> String {
    DEFAULT_HOST.to_string()
}

/// The editable fields of an identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentityFields {
    pub label: String,
    pub name: String,
    pub email: String,
    pub key_path: String,
    pub host: String,
}

/// Every location the module touches, plus the environment each spawned command gets.
#[derive(Clone, Debug)]
pub struct Paths {
    pub home: PathBuf,
    /// The zptah config dir, `~/.config/zptah` by default.
    pub config_dir: PathBuf,
    pub ssh_dir: PathBuf,
    /// The global git config file. `~/.gitconfig` by default.
    pub global_gitconfig: PathBuf,
    /// Added to the environment of every command. Empty for the real system.
    pub env: Vec<(String, String)>,
}

impl Paths {
    /// The real locations under the user's home.
    pub fn system() -> Option<Self> {
        let overrides = crate::scm::gui_env();
        Self::from_lookup(|key| {
            overrides
                .iter()
                .find_map(|(k, v)| (k == key).then(|| v.clone()))
                .or_else(|| std::env::var_os(key).map(|v| v.to_string_lossy().into_owned()))
        })
    }

    /// The layout under the home that `lookup` finds: `USERPROFILE` first on Windows, `HOME`
    /// first elsewhere, then `HOMEDRIVE` + `HOMEPATH`. `lookup` answers environment variables
    /// (the GUI environment first, then the process).
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let keys: [&str; 2] = if cfg!(windows) {
            ["USERPROFILE", "HOME"]
        } else {
            ["HOME", "USERPROFILE"]
        };
        let found = keys
            .into_iter()
            .find_map(|key| lookup(key).filter(|v| !v.is_empty()))
            .or_else(|| {
                let (drive, path) = (lookup("HOMEDRIVE")?, lookup("HOMEPATH")?);
                (!drive.is_empty() && !path.is_empty()).then(|| format!("{drive}{path}"))
            })?;
        Some(Self::under_home(PathBuf::from(found)))
    }

    /// The default layout under a given home, with no environment override.
    pub fn under_home(home: PathBuf) -> Self {
        Self {
            config_dir: home.join(".config").join("zptah"),
            ssh_dir: home.join(".ssh"),
            global_gitconfig: home.join(".gitconfig"),
            home,
            env: Vec::new(),
        }
    }

    /// A layout fully contained in `root`, with an environment that keeps git and ssh away from
    /// the real home. For tests.
    pub fn isolated(root: &Path) -> Self {
        let mut paths = Self::under_home(root.join("home"));
        let home = paths.home.to_string_lossy().into_owned();
        paths.env = vec![
            ("HOME".into(), home.clone()),
            ("USERPROFILE".into(), home.clone()),
            ("XDG_CONFIG_HOME".into(), format!("{home}/.config")),
            (
                "GIT_CONFIG_GLOBAL".into(),
                paths.global_gitconfig.to_string_lossy().into_owned(),
            ),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        ];
        paths
    }

    /// Where generated per-identity files and the backup live.
    pub fn git_dir(&self) -> PathBuf {
        self.config_dir.join("git")
    }

    pub fn identity_file(&self, id: &str) -> PathBuf {
        self.git_dir().join(format!("{id}.gitconfig"))
    }

    pub fn backup_file(&self) -> PathBuf {
        self.git_dir().join("gitconfig.backup")
    }
}

// ---------------------------------------------------------------------------------------------
// Runner
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Git,
    Ssh,
    SshKeygen,
    Gh,
}

impl Tool {
    fn binary(self) -> &'static str {
        match self {
            Tool::Git => "git",
            Tool::Ssh => "ssh",
            Tool::SshKeygen => "ssh-keygen",
            Tool::Gh => "gh",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Cmd {
    pub tool: Tool,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CmdOutput {
    /// `None` when the process was killed by a signal.
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl CmdOutput {
    pub fn success(&self) -> bool {
        self.code == Some(0)
    }

    fn combined(&self) -> String {
        format!("{}\n{}", self.stdout, self.stderr)
    }
}

/// Seam over `git`, `ssh`, `ssh-keygen` and `gh`. `Err` means the program could not be started.
pub trait IdentityRunner: Send + Sync {
    fn run(&self, cmd: &Cmd) -> Result<CmdOutput, String>;
}

/// Runs the real programs with the GUI PATH and no inherited `GIT_*` variable.
pub struct SystemRunner;

impl IdentityRunner for SystemRunner {
    fn run(&self, cmd: &Cmd) -> Result<CmdOutput, String> {
        let program = crate::scm::resolve_gui_binary(cmd.tool.binary())
            .unwrap_or_else(|| PathBuf::from(cmd.tool.binary()));
        let mut command = std::process::Command::new(program);
        command.args(&cmd.args);
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().to_uppercase().starts_with("GIT_") {
                command.env_remove(name);
            }
        }
        command.envs(crate::scm::gui_env());
        command.envs(cmd.env.iter().map(|(k, v)| (k, v)));
        if let Some(cwd) = &cmd.cwd {
            command.current_dir(cwd);
        }
        let output = command
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| format!("Could not run {}: {e}", cmd.tool.binary()))?;
        Ok(CmdOutput {
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }
}

fn cmd(paths: &Paths, tool: Tool, args: &[&str], cwd: Option<&Path>) -> Cmd {
    Cmd {
        tool,
        args: args.iter().map(|a| a.to_string()).collect(),
        cwd: cwd.map(Path::to_path_buf),
        env: paths.env.clone(),
    }
}

fn run_git(
    runner: &dyn IdentityRunner,
    paths: &Paths,
    args: &[&str],
    cwd: Option<&Path>,
) -> Result<CmdOutput, String> {
    runner.run(&cmd(paths, Tool::Git, args, cwd))
}

// ---------------------------------------------------------------------------------------------
// Store: identities and links
// ---------------------------------------------------------------------------------------------

pub fn list_identities(store: &Store) -> Result<Vec<Identity>, String> {
    match store.setting(IDENTITIES_SETTING)? {
        Some(text) => {
            serde_json::from_str(&text).map_err(|e| format!("Bad {IDENTITIES_SETTING}: {e}"))
        }
        None => Ok(Vec::new()),
    }
}

fn save_identities(store: &Store, list: &[Identity]) -> Result<(), String> {
    let text = serde_json::to_string(list).map_err(|e| e.to_string())?;
    store.save_setting(IDENTITIES_SETTING, &text)
}

/// `project path -> identity id`.
pub fn list_links(store: &Store) -> Result<BTreeMap<String, String>, String> {
    match store.setting(LINKS_SETTING)? {
        Some(text) => serde_json::from_str(&text).map_err(|e| format!("Bad {LINKS_SETTING}: {e}")),
        None => Ok(BTreeMap::new()),
    }
}

fn save_links(store: &Store, links: &BTreeMap<String, String>) -> Result<(), String> {
    let text = serde_json::to_string(links).map_err(|e| e.to_string())?;
    store.save_setting(LINKS_SETTING, &text)
}

/// The identity linked to `project`, when it still exists.
pub fn linked_identity(store: &Store, project: &str) -> Result<Option<Identity>, String> {
    let links = list_links(store)?;
    let Some(id) = links.get(project) else {
        return Ok(None);
    };
    Ok(list_identities(store)?.into_iter().find(|i| &i.id == id))
}

/// Projects that use identity `id`.
pub fn projects_using(store: &Store, id: &str) -> Result<Vec<String>, String> {
    Ok(list_links(store)?
        .into_iter()
        .filter_map(|(project, linked)| (linked == id).then_some(project))
        .collect())
}

/// Lower-case slug of `text`: `[a-z0-9-]`, never empty.
pub fn slugify(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "identity".into()
    } else {
        out
    }
}

fn validate(
    fields: &IdentityFields,
    others: &[Identity],
    own_id: Option<&str>,
) -> Result<(), String> {
    let single_line = |label: &str, value: &str| {
        if value.trim().is_empty() {
            Err(format!("{label} is required"))
        } else if value.contains(['\n', '\r', '\0']) {
            Err(format!("{label} must be a single line"))
        } else {
            Ok(())
        }
    };
    single_line("Label", &fields.label)?;
    single_line("Name", &fields.name)?;
    single_line("Email", &fields.email)?;
    single_line("SSH key", &fields.key_path)?;
    single_line("Host", &fields.host)?;
    if !fields.email.contains('@') {
        return Err("Email must contain @".into());
    }
    // `core.sshCommand` runs through `sh -c` with the path in double quotes.
    if let Some(bad) = fields
        .key_path
        .chars()
        .find(|c| matches!(c, '"' | '$' | '`'))
    {
        return Err(format!(
            "The SSH key path must not contain {bad}: git would pass it through a shell"
        ));
    }
    if fields.host.contains(char::is_whitespace) || fields.host.contains('@') {
        return Err("Host must be a plain host name".into());
    }
    let label = fields.label.trim().to_lowercase();
    if others
        .iter()
        .any(|i| Some(i.id.as_str()) != own_id && i.label.trim().to_lowercase() == label)
    {
        return Err("An identity with this label already exists".into());
    }
    Ok(())
}

fn normalized(fields: &IdentityFields) -> IdentityFields {
    IdentityFields {
        label: fields.label.trim().into(),
        name: fields.name.trim().into(),
        email: fields.email.trim().into(),
        key_path: fields.key_path.trim().into(),
        host: if fields.host.trim().is_empty() {
            DEFAULT_HOST.into()
        } else {
            fields.host.trim().into()
        },
    }
}

/// Runs the checks of [`create_identity`] without writing anything, so a caller can refuse
/// before it generates a key.
pub fn check_new_identity(store: &Store, fields: &IdentityFields) -> Result<(), String> {
    let fields = normalized(fields);
    validate(&fields, &list_identities(store)?, None)
}

pub fn create_identity(
    store: &Store,
    paths: &Paths,
    fields: &IdentityFields,
) -> Result<Identity, String> {
    let fields = normalized(fields);
    let mut list = list_identities(store)?;
    validate(&fields, &list, None)?;
    let base = slugify(&fields.label);
    let mut id = base.clone();
    let mut n = 2;
    while list.iter().any(|i| i.id == id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    let identity = Identity {
        id,
        label: fields.label,
        name: fields.name,
        email: fields.email,
        key_path: fields.key_path,
        host: fields.host,
    };
    write_identity_file(paths, &identity)?;
    list.push(identity.clone());
    save_identities(store, &list)?;
    Ok(identity)
}

/// Updates an identity and rewrites its generated file. Linked projects keep working because
/// the `includeIf` rule points at the same file.
pub fn update_identity(
    store: &Store,
    paths: &Paths,
    id: &str,
    fields: &IdentityFields,
) -> Result<Identity, String> {
    let fields = normalized(fields);
    let mut list = list_identities(store)?;
    validate(&fields, &list, Some(id))?;
    let slot = list
        .iter_mut()
        .find(|i| i.id == id)
        .ok_or_else(|| "Identity not found".to_string())?;
    slot.label = fields.label;
    slot.name = fields.name;
    slot.email = fields.email;
    slot.key_path = fields.key_path;
    slot.host = fields.host;
    let updated = slot.clone();
    write_identity_file(paths, &updated)?;
    save_identities(store, &list)?;
    Ok(updated)
}

#[derive(Debug, PartialEq, Eq)]
pub enum DeleteError {
    NotFound,
    /// Projects that still use the identity.
    InUse(Vec<String>),
    Other(String),
}

impl std::fmt::Display for DeleteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DeleteError::NotFound => write!(f, "Identity not found"),
            DeleteError::InUse(projects) => write!(
                f,
                "Identity is still used by {} project(s); unlink them first",
                projects.len()
            ),
            DeleteError::Other(msg) => write!(f, "{msg}"),
        }
    }
}

/// Prefix of the key files zptah generates (see [`default_key_path`]).
const GENERATED_KEY_PREFIX: &str = "id_ed25519_zptah_";

/// The key files deleting `identity` may remove: only a key zptah generated (named
/// `id_ed25519_zptah_*`), directly in the ssh dir, that no other identity uses, and only the
/// files that exist. A key picked from `~/.ssh` is never listed.
pub fn deletable_key_files(paths: &Paths, identity: &Identity, all: &[Identity]) -> Vec<PathBuf> {
    let key = PathBuf::from(&identity.key_path);
    let generated = key
        .file_name()
        .is_some_and(|n| n.to_string_lossy().starts_with(GENERATED_KEY_PREFIX));
    if !generated
        || key.parent() != Some(paths.ssh_dir.as_path())
        || all
            .iter()
            .any(|i| i.id != identity.id && i.key_path == identity.key_path)
    {
        return Vec::new();
    }
    let public = public_key_path(&key);
    [key, public]
        .into_iter()
        .filter(|f| std::fs::symlink_metadata(f).is_ok())
        .collect()
}

/// Deletes an identity. Refused while any project is linked to it. With `delete_key_files`
/// the files of [`deletable_key_files`] are removed too; any other key is kept.
pub fn delete_identity(
    store: &Store,
    paths: &Paths,
    id: &str,
    delete_key_files: bool,
) -> Result<(), DeleteError> {
    let mut list = list_identities(store).map_err(DeleteError::Other)?;
    let Some(pos) = list.iter().position(|i| i.id == id) else {
        return Err(DeleteError::NotFound);
    };
    let used = projects_using(store, id).map_err(DeleteError::Other)?;
    if !used.is_empty() {
        return Err(DeleteError::InUse(used));
    }
    let removed = list.remove(pos);
    let files = if delete_key_files {
        deletable_key_files(paths, &removed, &list)
    } else {
        Vec::new()
    };
    save_identities(store, &list).map_err(DeleteError::Other)?;
    match std::fs::remove_file(paths.identity_file(id)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(DeleteError::Other(format!(
                "Could not remove the identity file: {e}"
            )));
        }
    }
    for file in files {
        match std::fs::remove_file(&file) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(DeleteError::Other(format!(
                    "Could not remove a key file: {e}"
                )));
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Generated gitconfig
// ---------------------------------------------------------------------------------------------

/// Forward slashes, as git and ssh want them on every platform.
pub(crate) fn forward_slashes(text: &str) -> String {
    text.replace('\\', "/")
}

/// Quotes a git config value: `"` and `\` escaped, wrapped in double quotes.
fn config_quote(value: &str) -> String {
    let mut out = String::from('"');
    for ch in value.chars() {
        if ch == '"' || ch == '\\' {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

/// The text of `<id>.gitconfig`.
pub fn render_identity_file(identity: &Identity) -> String {
    let ssh = format!(
        "ssh -i \"{}\" -o IdentitiesOnly=yes",
        forward_slashes(&identity.key_path)
    );
    format!(
        "[user]\n\tname = {}\n\temail = {}\n[core]\n\tsshCommand = {}\n",
        config_quote(&identity.name),
        config_quote(&identity.email),
        config_quote(&ssh)
    )
}

fn write_identity_file(paths: &Paths, identity: &Identity) -> Result<(), String> {
    let dir = paths.git_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create the config dir: {e}"))?;
    std::fs::write(
        paths.identity_file(&identity.id),
        render_identity_file(identity),
    )
    .map_err(|e| format!("Could not write the identity file: {e}"))
}

// ---------------------------------------------------------------------------------------------
// includeIf rules
// ---------------------------------------------------------------------------------------------

/// Strips the Windows verbatim prefix that `canonicalize` adds (`\\?\C:\x` -> `C:\x`,
/// `\\?\UNC\srv\share` -> `\\srv\share`).
pub(crate) fn strip_verbatim(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        path.to_string()
    }
}

/// Escapes characters that git's `gitdir:` matcher treats as wildcards.
fn escape_glob(path: &str) -> String {
    let mut out = String::new();
    for ch in path.chars() {
        if matches!(ch, '*' | '?' | '[') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Git form of a folder: no verbatim prefix, forward slashes, one trailing slash, wildcards
/// escaped.
pub(crate) fn git_dir_pattern(path: &str) -> String {
    let mut text = forward_slashes(&strip_verbatim(path));
    while text.len() > 1 && text.ends_with('/') {
        text.pop();
    }
    text.push('/');
    escape_glob(&text)
}

fn include_prefix() -> &'static str {
    if cfg!(target_os = "linux") {
        "gitdir:"
    } else {
        // macOS and Windows file systems are case-insensitive by default.
        "gitdir/i:"
    }
}

/// The `includeIf.<condition>.path` keys for `project`: the canonical folder and, when it
/// differs, the folder as given.
pub fn include_keys(project: &Path) -> Vec<String> {
    let mut patterns = Vec::new();
    if let Ok(real) = std::fs::canonicalize(project) {
        patterns.push(git_dir_pattern(&real.to_string_lossy()));
    }
    let given = git_dir_pattern(&project.to_string_lossy());
    if !patterns.contains(&given) {
        patterns.push(given);
    }
    patterns
        .into_iter()
        .map(|p| format!("includeIf.{}{p}.path", include_prefix()))
        .collect()
}

fn config_values(
    runner: &dyn IdentityRunner,
    paths: &Paths,
    key: &str,
) -> Result<Vec<String>, String> {
    let out = run_git(
        runner,
        paths,
        &["config", "--global", "--get-all", key],
        None,
    )?;
    match out.code {
        Some(0) => {
            // One entry per distinct value: `--unset-all` removes every copy at once.
            let mut values: Vec<String> = Vec::new();
            for line in out.stdout.lines() {
                if !values.iter().any(|v| v == line) {
                    values.push(line.to_string());
                }
            }
            Ok(values)
        }
        Some(1) => Ok(Vec::new()),
        _ => Err(format!("git config failed: {}", out.stderr.trim())),
    }
}

fn config_git(runner: &dyn IdentityRunner, paths: &Paths, args: &[&str]) -> Result<(), String> {
    let out = run_git(runner, paths, args, None)?;
    if out.success() {
        Ok(())
    } else {
        let hint = if out.stderr.contains("fixed-value") || out.stderr.contains("unknown option") {
            " (git 2.30 or newer is needed)"
        } else {
            ""
        };
        Err(format!("git config failed: {}{hint}", out.stderr.trim()))
    }
}

/// Both places git reads the global config from: `~/.gitconfig` and the XDG file.
fn global_config_files(paths: &Paths) -> Vec<PathBuf> {
    let mut files = vec![paths.global_gitconfig.clone()];
    let xdg = paths
        .env
        .iter()
        .find_map(|(k, v)| (k == "XDG_CONFIG_HOME").then(|| PathBuf::from(v)))
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from))
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| paths.home.join(".config"))
        .join("git")
        .join("config");
    files.push(xdg);
    files
}

/// The global git config file git writes: `~/.gitconfig`, or the XDG file when only that one
/// exists (and `GIT_CONFIG_GLOBAL` does not pick a file).
fn global_config_source(paths: &Paths) -> PathBuf {
    if paths.global_gitconfig.is_file() || paths.env.iter().any(|(k, _)| k == "GIT_CONFIG_GLOBAL") {
        return paths.global_gitconfig.clone();
    }
    let xdg = global_config_files(paths).remove(1);
    if xdg.is_file() {
        xdg
    } else {
        paths.global_gitconfig.clone()
    }
}

/// Copies the global git config to `<config dir>/git/gitconfig.backup` once, before the first
/// write. When there is none yet, a marker records that, so a later write is not mistaken for
/// the original.
fn ensure_backup(paths: &Paths) -> Result<(), String> {
    let backup = paths.backup_file();
    let marker = paths.git_dir().join("gitconfig.backup.none");
    if backup.exists() || marker.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(paths.git_dir())
        .map_err(|e| format!("Could not create the config dir: {e}"))?;
    let source = global_config_source(paths);
    if !source.is_file() {
        return std::fs::write(&marker, "There was no global git config before zptah.\n")
            .map_err(|e| format!("Could not write the backup marker: {e}"));
    }
    std::fs::copy(&source, &backup)
        .map(|_| ())
        .map_err(|e| format!("Could not back up the global git config: {e}"))
}

fn is_ours(paths: &Paths, value: &str) -> bool {
    let dir = forward_slashes(&paths.git_dir().to_string_lossy());
    forward_slashes(value).starts_with(&format!("{}/", dir.trim_end_matches('/')))
}

/// `project path -> the includeIf keys written for it`, so an unlink still finds the rules after
/// the folder moved or was removed.
pub const RULES_SETTING: &str = "project-git-identity-rules.v1";

fn list_rules(store: &Store) -> Result<BTreeMap<String, Vec<String>>, String> {
    match store.setting(RULES_SETTING)? {
        Some(text) => serde_json::from_str(&text).map_err(|e| format!("Bad {RULES_SETTING}: {e}")),
        None => Ok(BTreeMap::new()),
    }
}

fn save_rules(store: &Store, rules: &BTreeMap<String, Vec<String>>) -> Result<(), String> {
    let text = serde_json::to_string(rules).map_err(|e| e.to_string())?;
    store.save_setting(RULES_SETTING, &text)
}

/// Removes the values zptah added for `project` (files under the zptah git dir), never a
/// foreign one. `recorded` are the keys written at link time.
fn remove_rules(
    runner: &dyn IdentityRunner,
    paths: &Paths,
    project: &Path,
    recorded: &[String],
) -> Result<(), String> {
    let mut keys = include_keys(project);
    for key in recorded {
        if !keys.contains(key) {
            keys.push(key.clone());
        }
    }
    remove_ours(runner, paths, &keys)
}

/// Unsets zptah's own values (files under the zptah git dir) under each of `keys`.
fn remove_ours(runner: &dyn IdentityRunner, paths: &Paths, keys: &[String]) -> Result<(), String> {
    for key in keys {
        for value in config_values(runner, paths, key)? {
            if is_ours(paths, &value) {
                ensure_backup(paths)?;
                config_git(
                    runner,
                    paths,
                    &[
                        "config",
                        "--global",
                        "--fixed-value",
                        "--unset-all",
                        key,
                        &value,
                    ],
                )?;
            }
        }
    }
    Ok(())
}

fn find_identity(store: &Store, id: &str) -> Result<Identity, String> {
    list_identities(store)?
        .into_iter()
        .find(|i| i.id == id)
        .ok_or_else(|| "Identity not found".to_string())
}

/// The git half of a link: identity file and `includeIf` rules. Needs no store. Returns the
/// keys that now hold the rule.
fn apply_link(
    paths: &Paths,
    runner: &dyn IdentityRunner,
    identity: &Identity,
    project: &str,
    recorded: &[String],
) -> Result<Vec<String>, String> {
    if !Path::new(project).is_dir() {
        return Err("The project folder does not exist".into());
    }
    write_identity_file(paths, identity)?;
    let file = forward_slashes(&paths.identity_file(&identity.id).to_string_lossy());
    let keys = include_keys(Path::new(project));
    // Rules recorded for an earlier location of the project are stale now.
    let stale: Vec<String> = recorded
        .iter()
        .filter(|k| !keys.contains(k))
        .cloned()
        .collect();
    remove_ours(runner, paths, &stale)?;
    // Drop any zptah rule pointing at another identity file, keep ones already on this file.
    for key in &keys {
        for value in config_values(runner, paths, key)? {
            if is_ours(paths, &value) && forward_slashes(&value) != file {
                ensure_backup(paths)?;
                config_git(
                    runner,
                    paths,
                    &[
                        "config",
                        "--global",
                        "--fixed-value",
                        "--unset-all",
                        key,
                        &value,
                    ],
                )?;
            }
        }
    }
    for key in &keys {
        if config_values(runner, paths, key)?
            .iter()
            .any(|v| forward_slashes(v) == file)
        {
            continue;
        }
        ensure_backup(paths)?;
        config_git(runner, paths, &["config", "--global", "--add", key, &file])?;
    }
    Ok(keys)
}

fn record_link(store: &Store, project: &str, id: &str, keys: Vec<String>) -> Result<(), String> {
    let mut links = list_links(store)?;
    links.insert(project.to_string(), id.to_string());
    save_links(store, &links)?;
    let mut rules = list_rules(store)?;
    rules.insert(project.to_string(), keys);
    save_rules(store, &rules)
}

fn record_unlink(store: &Store, project: &str) -> Result<(), String> {
    let mut links = list_links(store)?;
    if links.remove(project).is_some() {
        save_links(store, &links)?;
    }
    let mut rules = list_rules(store)?;
    if rules.remove(project).is_some() {
        save_rules(store, &rules)?;
    }
    Ok(())
}

/// Links `project` to identity `id`: writes the identity file, adds the `includeIf` rules
/// (idempotent) and records the link. A previous zptah rule for the project is replaced.
pub fn link_project(
    store: &Store,
    paths: &Paths,
    runner: &dyn IdentityRunner,
    project: &str,
    id: &str,
) -> Result<(), String> {
    let identity = find_identity(store, id)?;
    let recorded = list_rules(store)?.remove(project).unwrap_or_default();
    let keys = apply_link(paths, runner, &identity, project, &recorded)?;
    record_link(store, project, id, keys)
}

fn lock(db: &std::sync::Mutex<Store>) -> Result<std::sync::MutexGuard<'_, Store>, String> {
    db.lock()
        .map_err(|_| "Native session store unavailable".to_string())
}

/// [`link_project`] for a shared store: the lock is held only while settings are read or
/// written, never while `git` runs.
pub fn link_project_shared(
    db: &std::sync::Mutex<Store>,
    paths: &Paths,
    runner: &dyn IdentityRunner,
    project: &str,
    id: &str,
) -> Result<(), String> {
    let (identity, recorded) = {
        let store = lock(db)?;
        (
            find_identity(&store, id)?,
            list_rules(&store)?.remove(project).unwrap_or_default(),
        )
    };
    let keys = apply_link(paths, runner, &identity, project, &recorded)?;
    record_link(&*lock(db)?, project, id, keys)
}

/// Unlinks `project`: removes exactly the rules zptah added and the link record. The identity
/// stays.
pub fn unlink_project(
    store: &Store,
    paths: &Paths,
    runner: &dyn IdentityRunner,
    project: &str,
) -> Result<(), String> {
    let recorded = list_rules(store)?.remove(project).unwrap_or_default();
    remove_rules(runner, paths, Path::new(project), &recorded)?;
    record_unlink(store, project)
}

/// [`unlink_project`] for a shared store (see [`link_project_shared`]).
pub fn unlink_project_shared(
    db: &std::sync::Mutex<Store>,
    paths: &Paths,
    runner: &dyn IdentityRunner,
    project: &str,
) -> Result<(), String> {
    let recorded = list_rules(&*lock(db)?)?.remove(project).unwrap_or_default();
    remove_rules(runner, paths, Path::new(project), &recorded)?;
    record_unlink(&*lock(db)?, project)
}

// ---------------------------------------------------------------------------------------------
// Effective identity
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EffectiveSource {
    /// `.git/config` of the repository.
    Repo,
    /// A file generated by zptah.
    Zptah,
    /// The global git config itself.
    Global,
    /// Another included file (an existing zit or hand-written `includeIf`) or a system config.
    OtherInclude,
    /// Command line or environment.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectiveIdentity {
    pub email: Option<String>,
    pub name: Option<String>,
    /// The file that sets `user.email`, as git reports it.
    pub origin: Option<String>,
    pub source: EffectiveSource,
}

/// `git config --show-origin --null --get` prints `file:<path>\0<value>\0`, unquoted.
fn parse_show_origin(out: &str) -> Option<(String, String)> {
    let (origin, value) = out.trim_end_matches('\0').rsplit_once('\0')?;
    Some((origin.to_string(), value.trim().to_string()))
}

fn classify_origin(paths: &Paths, origin: &str) -> EffectiveSource {
    let Some(file) = origin.strip_prefix("file:") else {
        return EffectiveSource::Other;
    };
    let norm = forward_slashes(file);
    if is_ours(paths, &norm) {
        EffectiveSource::Zptah
    } else if norm == ".git/config"
        || norm.ends_with("/.git/config")
        || norm.ends_with("config.worktree")
    {
        EffectiveSource::Repo
    } else if global_config_files(paths)
        .iter()
        .any(|global| same_file(Path::new(file), global))
    {
        EffectiveSource::Global
    } else {
        EffectiveSource::OtherInclude
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// What git would use as `user.email` and `user.name` inside `project`, and where it comes
/// from. Read-only.
pub fn effective_identity(
    runner: &dyn IdentityRunner,
    paths: &Paths,
    project: &Path,
) -> Result<EffectiveIdentity, String> {
    let read = |key: &str| -> Result<Option<(String, String)>, String> {
        let out = run_git(
            runner,
            paths,
            &["config", "--show-origin", "--null", "--get", key],
            Some(project),
        )?;
        match out.code {
            Some(0) => Ok(parse_show_origin(&out.stdout)),
            Some(1) => Ok(None),
            _ => Err(format!("git config failed: {}", out.stderr.trim())),
        }
    };
    let email = read("user.email")?;
    let name = read("user.name")?;
    let source = email
        .as_ref()
        .map(|(origin, _)| classify_origin(paths, origin))
        .unwrap_or(EffectiveSource::Other);
    Ok(EffectiveIdentity {
        origin: email.as_ref().map(|(o, _)| o.clone()),
        email: email.map(|(_, v)| v),
        name: name.map(|(_, v)| v),
        source,
    })
}

// ---------------------------------------------------------------------------------------------
// SSH keys
// ---------------------------------------------------------------------------------------------

pub fn public_key_path(key: &Path) -> PathBuf {
    if key.extension().is_some_and(|e| e == "pub") {
        key.to_path_buf()
    } else {
        let mut name = key.as_os_str().to_os_string();
        name.push(".pub");
        PathBuf::from(name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyFiles {
    pub private_path: PathBuf,
    pub public_path: PathBuf,
}

/// The default key path for a label: `<ssh dir>/id_ed25519_zptah_<slug>`.
pub fn default_key_path(paths: &Paths, label: &str) -> PathBuf {
    paths.ssh_dir.join(format!(
        "id_ed25519_zptah_{}",
        slugify(label).replace('-', "_")
    ))
}

/// Generates an ed25519 key without a passphrase at `key_path`. Never overwrites: fails when
/// the private or the public file exists (also a dangling symlink).
pub fn generate_key(
    runner: &dyn IdentityRunner,
    paths: &Paths,
    key_path: &Path,
    email: &str,
) -> Result<KeyFiles, String> {
    let public = public_key_path(key_path);
    for file in [key_path, public.as_path()] {
        if std::fs::symlink_metadata(file).is_ok() {
            return Err(format!(
                "{} already exists; it is not overwritten",
                file.display()
            ));
        }
    }
    if email.trim().is_empty() || email.contains(['\n', '\r']) {
        return Err("Email is required for the key comment".into());
    }
    if let Some(dir) = key_path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("Could not create the ssh dir: {e}"))?;
        #[cfg(unix)]
        if dir == paths.ssh_dir {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
    }
    let key_arg = key_path.to_string_lossy().into_owned();
    let out = runner.run(&cmd(
        paths,
        Tool::SshKeygen,
        &[
            "-t",
            "ed25519",
            "-C",
            email.trim(),
            "-f",
            &key_arg,
            "-N",
            "",
        ],
        None,
    ))?;
    if !out.success() {
        return Err(format!("ssh-keygen failed: {}", out.stderr.trim()));
    }
    Ok(KeyFiles {
        private_path: key_path.to_path_buf(),
        public_path: public,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExistingKey {
    pub private_path: PathBuf,
    pub public_path: PathBuf,
}

/// Private keys in the ssh dir that have a `.pub` next to them. Only file names are looked at;
/// no key is read.
pub fn list_existing_keys(paths: &Paths) -> Vec<ExistingKey> {
    let Ok(entries) = std::fs::read_dir(&paths.ssh_dir) else {
        return Vec::new();
    };
    let mut keys: Vec<ExistingKey> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_none_or(|e| e != "pub"))
        .filter_map(|private_path| {
            let public_path = public_key_path(&private_path);
            public_path.is_file().then_some(ExistingKey {
                private_path,
                public_path,
            })
        })
        .collect();
    keys.sort_by(|a, b| a.private_path.cmp(&b.private_path));
    keys
}

/// The public key text for a key path (private or `.pub`), trimmed.
pub fn read_public_key(key_path: &Path) -> Result<String, String> {
    let public = public_key_path(key_path);
    let text = std::fs::read_to_string(&public)
        .map_err(|e| format!("Could not read {}: {e}", public.display()))?;
    let text = text.trim().to_string();
    if !text.starts_with("ssh-") && !text.starts_with("ecdsa-") && !text.starts_with("sk-") {
        return Err("The .pub file does not hold a public key".into());
    }
    Ok(text)
}

// ---------------------------------------------------------------------------------------------
// GitHub
// ---------------------------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
pub enum UploadError {
    /// `gh` is not installed or could not start.
    GhUnavailable(String),
    /// The token lacks the `admin:public_key` scope. Fix: [`REFRESH_SCOPE_COMMAND`], or copy the
    /// public key and open [`NEW_KEY_URL`].
    MissingScope,
    Other(String),
}

impl std::fmt::Display for UploadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UploadError::GhUnavailable(m) | UploadError::Other(m) => write!(f, "{m}"),
            UploadError::MissingScope => {
                write!(
                    f,
                    "gh needs the admin:public_key scope. Run: {REFRESH_SCOPE_COMMAND}"
                )
            }
        }
    }
}

/// The GitHub login `gh` is signed in as (`gh api user`).
pub fn gh_account(runner: &dyn IdentityRunner, paths: &Paths) -> Result<String, UploadError> {
    let out = runner
        .run(&cmd(paths, Tool::Gh, &["api", "user"], None))
        .map_err(UploadError::GhUnavailable)?;
    if !out.success() {
        return Err(UploadError::Other(format!(
            "gh could not read the account: {}",
            out.stderr.trim()
        )));
    }
    serde_json::from_str::<serde_json::Value>(&out.stdout)
        .ok()
        .and_then(|v| v.get("login")?.as_str().map(str::to_string))
        .ok_or_else(|| UploadError::Other("gh returned no login".into()))
}

/// True when gh's failure text says the token lacks the key-upload scope.
pub fn is_missing_scope(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.contains("admin:public_key")
        || (lower.contains("scope") && lower.contains("public"))
        || lower.contains("insufficient oauth scopes")
}

/// `gh ssh-key add <pub> --title "zptah <label>"`.
pub fn upload_public_key(
    runner: &dyn IdentityRunner,
    paths: &Paths,
    public_key: &Path,
    label: &str,
) -> Result<(), UploadError> {
    let title = format!("zptah {label}");
    let pub_arg = public_key.to_string_lossy().into_owned();
    let out = runner
        .run(&cmd(
            paths,
            Tool::Gh,
            &["ssh-key", "add", &pub_arg, "--title", &title],
            None,
        ))
        .map_err(UploadError::GhUnavailable)?;
    if out.success() {
        return Ok(());
    }
    let text = out.combined();
    if is_missing_scope(&text) {
        return Err(UploadError::MissingScope);
    }
    Err(UploadError::Other(format!(
        "gh ssh-key add failed: {}",
        out.stderr.trim()
    )))
}

// ---------------------------------------------------------------------------------------------
// ssh -T
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshTest {
    pub ok: bool,
    /// The account the host reports (`Hi <user>!`).
    pub user: Option<String>,
    pub message: String,
}

/// Parses the greeting of `ssh -T git@github.com` ("Hi user! You've successfully
/// authenticated...") and the GitLab form ("Welcome to GitLab, @user!").
pub fn parse_ssh_greeting(text: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("Hi ") {
            if let Some((user, _)) = rest.split_once('!') {
                if !user.is_empty() && !user.contains(char::is_whitespace) {
                    return Some(user.to_string());
                }
            }
        }
        if let Some(rest) = line.strip_prefix("Welcome to GitLab, @") {
            if let Some((user, _)) = rest.split_once('!') {
                return Some(user.to_string());
            }
        }
    }
    None
}

/// Runs `ssh -T -i <key> -o IdentitiesOnly=yes git@<host>` (exit 1 is success on GitHub).
pub fn test_ssh(
    runner: &dyn IdentityRunner,
    paths: &Paths,
    key_path: &Path,
    host: &str,
) -> Result<SshTest, String> {
    let key = forward_slashes(&key_path.to_string_lossy());
    let target = format!("git@{host}");
    let out = runner.run(&cmd(
        paths,
        Tool::Ssh,
        &[
            "-T",
            "-i",
            &key,
            "-o",
            "IdentitiesOnly=yes",
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=accept-new",
            "-o",
            "ConnectTimeout=10",
            &target,
        ],
        None,
    ))?;
    let text = out.combined();
    if let Some(user) = parse_ssh_greeting(&text) {
        return Ok(SshTest {
            ok: true,
            message: format!("Authenticated as {user}"),
            user: Some(user),
        });
    }
    let message = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("ssh gave no output")
        .to_string();
    Ok(SshTest {
        ok: false,
        user: None,
        message,
    })
}

// ---------------------------------------------------------------------------------------------
// Remote URL
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteKind {
    Https,
    Ssh,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteInfo {
    pub name: String,
    pub url: String,
    pub kind: RemoteKind,
    /// The SSH form of an HTTPS URL, when one can be computed.
    pub ssh_url: Option<String>,
}

pub fn classify_remote_url(url: &str) -> RemoteKind {
    let url = url.trim();
    if url.starts_with("https://") || url.starts_with("http://") {
        RemoteKind::Https
    } else if url.starts_with("ssh://") || url.starts_with("git@") || is_scp_like(url) {
        RemoteKind::Ssh
    } else {
        RemoteKind::Other
    }
}

fn is_scp_like(url: &str) -> bool {
    match url.split_once(':') {
        Some((host, path)) => {
            !host.is_empty() && !path.starts_with("//") && !host.contains('/') && host.contains('@')
        }
        None => false,
    }
}

/// `https://github.com/owner/repo(.git)` -> `git@github.com:owner/repo(.git)`. `None` for
/// anything that is not a plain HTTPS URL with a host and a path, or that carries credentials.
pub fn ssh_url_for(url: &str) -> Option<String> {
    let rest = url.trim().strip_prefix("https://")?;
    let (host, path) = rest.split_once('/')?;
    if host.is_empty() || host.contains('@') || host.contains(':') {
        return None;
    }
    let path = path.trim_matches('/');
    if path.is_empty() || !path.contains('/') {
        return None;
    }
    Some(format!("git@{host}:{path}"))
}

/// The `origin` remote of `project`, or `None` when it has none.
pub fn inspect_remote(
    runner: &dyn IdentityRunner,
    paths: &Paths,
    project: &Path,
) -> Result<Option<RemoteInfo>, String> {
    let out = run_git(
        runner,
        paths,
        &["remote", "get-url", "origin"],
        Some(project),
    )?;
    if !out.success() {
        return Ok(None);
    }
    let url = out.stdout.trim().to_string();
    if url.is_empty() {
        return Ok(None);
    }
    Ok(Some(RemoteInfo {
        name: "origin".into(),
        kind: classify_remote_url(&url),
        ssh_url: ssh_url_for(&url),
        url,
    }))
}

/// `git remote set-url origin <ssh url>` for an HTTPS origin.
pub fn switch_remote_to_ssh(
    runner: &dyn IdentityRunner,
    paths: &Paths,
    project: &Path,
) -> Result<String, String> {
    let info = inspect_remote(runner, paths, project)?.ok_or("The project has no origin remote")?;
    let ssh = info
        .ssh_url
        .ok_or("The origin URL cannot be converted to SSH")?;
    let out = run_git(
        runner,
        paths,
        &["remote", "set-url", "origin", &ssh],
        Some(project),
    )?;
    if !out.success() {
        return Err(format!("git remote set-url failed: {}", out.stderr.trim()));
    }
    Ok(ssh)
}

#[cfg(test)]
mod tests;
