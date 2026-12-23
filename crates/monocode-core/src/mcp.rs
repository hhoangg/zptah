use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::scm::shell::dirs_home;

mod account;
mod project;
pub use account::{
    account_env, add_from_cli_login, approval_folder, approve, approve_for, auth_kind,
    claude_health_for, config_file, only_in_cli_login, only_in_cli_login_for, plain_login_error,
    AuthKind, CliOnly, LoginCommand,
};
pub use project::{approval, project_dir_with_server, user_settings_file, Approval};

fn expand_home(path: &str) -> PathBuf {
    crate::scm::expand_home(Path::new(path))
}

fn claude_desktop_config(home: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        home.join("Library/Application Support/Claude/claude_desktop_config.json")
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData/Roaming"))
            .join("Claude/claude_desktop_config.json")
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        home.join(".config/Claude/claude_desktop_config.json")
    }
}

fn server_from_json(provider: &str, name: &str, config: &str) -> Result<(String, Value), String> {
    let value: Value = serde_json::from_str(config).map_err(|e| format!("Invalid JSON: {e}"))?;
    let (name, mut server) = if let Some(servers) = value.get("mcpServers") {
        let servers = servers.as_object().ok_or("mcpServers must be an object")?;
        if servers.len() != 1 {
            return Err("Add one server at a time".into());
        }
        let (server_name, server) = servers.iter().next().unwrap();
        if !name.trim().is_empty() && name.trim() != server_name {
            return Err("Name does not match the mcpServers entry".into());
        }
        (server_name.clone(), server.clone())
    } else {
        (name.trim().to_owned(), value)
    };
    if name.is_empty() || name.chars().any(char::is_control) {
        return Err("Server name cannot be empty or contain control characters".into());
    }
    if provider != "opencode"
        && !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err("Server name must use letters, numbers, hyphens, or underscores".into());
    }
    if !server.is_object() {
        return Err("Server configuration must be an object".into());
    }
    if provider == "opencode" {
        if let Some(parts) = server.get("command").and_then(Value::as_array) {
            let parts = parts
                .iter()
                .map(|part| {
                    part.as_str()
                        .filter(|text| !text.is_empty())
                        .map(str::to_owned)
                })
                .collect::<Option<Vec<_>>>()
                .ok_or("OpenCode command must contain non-empty strings")?;
            let (command, args) = parts
                .split_first()
                .ok_or("OpenCode command cannot be empty")?;
            let object = server.as_object_mut().unwrap();
            if object.contains_key("args") {
                return Err("Use either a command array or separate args".into());
            }
            object.insert("command".into(), Value::String(command.clone()));
            object.insert("args".into(), serde_json::json!(args));
        }
    }
    let command = server
        .get("command")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.is_empty());
    let url = server
        .get("url")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.is_empty());
    if command == url {
        return Err("Server needs either a command or a URL".into());
    }
    Ok((name, server))
}

pub fn mcp_add(
    cwd: String,
    provider: String,
    scope: String,
    name: String,
    config: String,
) -> Result<(), String> {
    mcp_add_for(cwd, provider, scope, name, config, None, None)
}

/// [`mcp_add`] where a Claude server goes into `account`'s own config instead of the CLI login's,
/// and a Codex server into `codex_home` (the selected Codex account's `CODEX_HOME`) instead of the
/// app's `CODEX_HOME` / `~/.codex`.
pub fn mcp_add_for(
    cwd: String,
    provider: String,
    scope: String,
    name: String,
    config: String,
    account: Option<&crate::accounts::Profile>,
    codex_home: Option<&Path>,
) -> Result<(), String> {
    let (name, server) = server_from_json(&provider, &name, &config)?;
    let binary_path = crate::provider::resolve(crate::provider::Kind::from_id(&provider))
        .map(|p| p.to_string_lossy().into_owned());
    {
        let home = dirs_home().ok_or("Home directory not found")?;
        let project = expand_home(&cwd);
        if !project.is_dir() {
            return Err("Project directory does not exist".into());
        }
        match provider.as_str() {
            "cursor" | "claude_desktop" => {
                let path = match (provider.as_str(), scope.as_str()) {
                    ("cursor", "user") => Path::new(&home).join(".cursor/mcp.json"),
                    ("cursor", "project") => project.join(".cursor/mcp.json"),
                    ("claude_desktop", "user") => claude_desktop_config(Path::new(&home)),
                    _ => return Err("Unsupported scope for this provider".into()),
                };
                if provider == "claude_desktop" && server.get("command").is_none() {
                    return Err("Claude Desktop local configuration requires a command".into());
                }
                write_json_server(&path, &name, server)
            }
            "opencode" => {
                if !matches!(scope.as_str(), "user" | "project") {
                    return Err("Invalid OpenCode MCP scope".into());
                }
                let major = opencode_major_version(&cwd, binary_path.as_deref())?;
                let override_path = std::env::var_os("OPENCODE_CONFIG").map(PathBuf::from);
                let path = opencode_config_path(
                    Path::new(&home),
                    &project,
                    &scope,
                    override_path.as_deref(),
                );
                write_opencode_server(&path, &name, server, major)
            }
            "claude" => add_mcp_via_cli(
                &provider,
                &scope,
                &cwd,
                &name,
                &server,
                binary_path.as_deref(),
                account,
            ),
            "codex" => {
                if scope != "user" {
                    return Err("Codex adds user-scoped servers only".into());
                }
                let codex_home = codex_home
                    .map(Path::to_path_buf)
                    .or_else(|| std::env::var_os("CODEX_HOME").map(PathBuf::from))
                    .unwrap_or_else(|| Path::new(&home).join(".codex"));
                write_codex_server(&codex_home.join("config.toml"), &name, &server)
            }
            _ => Err("Unsupported MCP provider".into()),
        }
    }
}

fn opencode_config_path(
    home: &Path,
    project: &Path,
    scope: &str,
    override_path: Option<&Path>,
) -> PathBuf {
    if scope == "user" {
        if let Some(path) = override_path {
            return path.to_path_buf();
        }
    }
    let directory = if scope == "user" {
        home.join(".config/opencode")
    } else {
        project.to_path_buf()
    };
    let candidates: &[&str] = if scope == "user" {
        &["opencode.json", "opencode.jsonc"]
    } else {
        &[
            "opencode.json",
            "opencode.jsonc",
            ".opencode/opencode.json",
            ".opencode/opencode.jsonc",
        ]
    };
    candidates
        .iter()
        .map(|name| directory.join(name))
        .find(|path| path.exists())
        .unwrap_or_else(|| directory.join("opencode.json"))
}

fn normalize_opencode_server(server: Value, major: u32) -> Result<Value, String> {
    let mut object = server
        .as_object()
        .ok_or("Server configuration must be an object")?
        .clone();
    let local = object.get("command").is_some();
    let allowed: &[&str] = if local {
        &[
            "type",
            "command",
            "args",
            "env",
            "environment",
            "enabled",
            "disabled",
            "cwd",
            "timeout",
            "codemode",
            "protocol",
        ]
    } else {
        &[
            "type", "url", "headers", "enabled", "disabled", "oauth", "timeout", "codemode",
            "protocol",
        ]
    };
    if let Some(key) = object.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(format!("OpenCode configuration cannot preserve '{key}'"));
    }
    let kind = object
        .remove("type")
        .and_then(|value| value.as_str().map(str::to_owned));
    if local {
        if !matches!(kind.as_deref(), None | Some("stdio") | Some("local")) {
            return Err("OpenCode local server type must be local".into());
        }
        let command = object
            .remove("command")
            .ok_or("Local server needs a command")?;
        let mut parts = if let Some(command) = command.as_str() {
            vec![Value::String(command.to_owned())]
        } else {
            command
                .as_array()
                .cloned()
                .ok_or("OpenCode command must be an array or string")?
        };
        if let Some(args) = object.remove("args") {
            parts.extend(
                args.as_array()
                    .ok_or("args must be an array")?
                    .iter()
                    .cloned(),
            );
        }
        if parts.is_empty()
            || parts
                .iter()
                .any(|part| part.as_str().is_none_or(str::is_empty))
        {
            return Err("OpenCode command must contain non-empty strings".into());
        }
        if object.contains_key("env") && object.contains_key("environment") {
            return Err("Use either env or environment".into());
        }
        if let Some(environment) = object
            .remove("env")
            .or_else(|| object.remove("environment"))
        {
            let values = environment
                .as_object()
                .ok_or("environment must be an object")?;
            if values.values().any(|value| !value.is_string()) {
                return Err("environment values must be strings".into());
            }
            object.insert("environment".into(), environment);
        }
        object.insert("command".into(), Value::Array(parts));
        object.insert("type".into(), Value::String("local".into()));
    } else {
        if !matches!(
            kind.as_deref(),
            None | Some("http") | Some("sse") | Some("remote")
        ) {
            return Err("OpenCode remote server type must be remote".into());
        }
        let url = object
            .get("url")
            .and_then(Value::as_str)
            .ok_or("Remote server needs a URL")?;
        let parsed = url::Url::parse(url).map_err(|_| "Invalid server URL")?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err("MCP URL must use HTTP or HTTPS".into());
        }
        object.insert("type".into(), Value::String("remote".into()));
    }
    if major == 1 {
        if let Some(disabled) = object.remove("disabled") {
            object.insert(
                "enabled".into(),
                Value::Bool(!disabled.as_bool().ok_or("disabled must be a boolean")?),
            );
        }
    } else if let Some(enabled) = object.remove("enabled") {
        object.insert(
            "disabled".into(),
            Value::Bool(!enabled.as_bool().ok_or("enabled must be a boolean")?),
        );
    }
    Ok(Value::Object(object))
}

fn is_opencode_timeout_settings(value: &Value) -> bool {
    value.as_object().is_some_and(|timeouts| {
        timeouts.iter().all(|(key, value)| {
            matches!(key.as_str(), "startup" | "catalog" | "execution")
                && value
                    .as_f64()
                    .is_some_and(|milliseconds| milliseconds > 0.0 && milliseconds.fract() == 0.0)
        })
    })
}

fn write_opencode_server(path: &Path, name: &str, server: Value, major: u32) -> Result<(), String> {
    let server = normalize_opencode_server(server, major)?;
    write_json_config(path, |root| {
        let object = root
            .as_object_mut()
            .ok_or("Existing config must be a JSON object")?;
        let mcp = object.entry("mcp").or_insert_with(|| serde_json::json!({}));
        let mcp = mcp
            .as_object_mut()
            .ok_or("Existing mcp must be an object")?;
        let servers = if major == 1 {
            if mcp
                .get("servers")
                .and_then(Value::as_object)
                .is_some_and(|nested| nested.values().all(Value::is_object))
            {
                return Err("Existing OpenCode config uses the 2.x MCP layout".into());
            }
            mcp
        } else {
            if mcp.iter().any(|(key, value)| {
                key != "servers"
                    && value.is_object()
                    && !(key == "timeout" && is_opencode_timeout_settings(value))
            }) {
                return Err("Existing OpenCode config uses the 1.x MCP layout".into());
            }
            mcp.entry("servers")
                .or_insert_with(|| serde_json::json!({}))
                .as_object_mut()
                .ok_or("Existing mcp.servers must be an object")?
        };
        if servers.contains_key(name) {
            return Err(format!("{name} is already configured in this file"));
        }
        servers.insert(name.to_owned(), server.clone());
        Ok(())
    })
}

fn write_json_server(path: &Path, name: &str, server: Value) -> Result<(), String> {
    write_json_config(path, |root| {
        let object = root
            .as_object_mut()
            .ok_or("Existing config must be a JSON object")?;
        let servers = object
            .entry("mcpServers")
            .or_insert_with(|| serde_json::json!({}));
        let servers = servers
            .as_object_mut()
            .ok_or("Existing mcpServers must be an object")?;
        if servers.contains_key(name) {
            return Err(format!("{name} is already configured in this file"));
        }
        servers.insert(name.to_owned(), server.clone());
        Ok(())
    })
}

/// Rewrites a JSON config for servers we manage. Files get mode 0600.
fn write_json_config(
    path: &Path,
    update: impl FnMut(&mut Value) -> Result<(), String>,
) -> Result<(), String> {
    write_json_file(path, update, false)
}

/// What a file looked like when it was read, to notice another process writing it meanwhile.
fn stamp(path: &Path) -> Option<(std::time::SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Read, edit and atomically replace a JSON file.
///
/// - The target is resolved through symlinks first, so a linked config stays a link.
/// - The advisory lock lives in the temp dir (named by a hash of the real path), never next to the
///   user's file. It is never deleted, because another process may hold it.
/// - The only file created next to the target is the temp file for the rename, removed on every
///   failure path.
/// - A running Claude rewrites its config often: if the file changed between the read and the
///   rename, the edit is applied again to the new content (a few times), then it fails.
/// - `keep_mode` keeps the permissions of an existing file; a new file is always 0600.
fn write_json_file(
    path: &Path,
    mut update: impl FnMut(&mut Value) -> Result<(), String>,
    keep_mode: bool,
) -> Result<(), String> {
    write_config_file(
        path,
        |raw| {
            let mut root: Value = match raw {
                Some(raw) => serde_json::from_str(raw)
                    .or_else(|_| serde_json::from_str(&strip_jsonc(raw)))
                    .map_err(|e| format!("Existing config is invalid JSON: {e}"))?,
                None => serde_json::json!({}),
            };
            update(&mut root)?;
            serde_json::to_vec_pretty(&root).map_err(|e| e.to_string())
        },
        keep_mode,
    )
}

/// [`write_json_file`] for any format: `update` gets the current text (`None` when the file does
/// not exist yet) and returns the new bytes. Same locking, atomic rename and permissions.
fn write_config_file(
    path: &Path,
    mut update: impl FnMut(Option<&str>) -> Result<Vec<u8>, String>,
    keep_mode: bool,
) -> Result<(), String> {
    let parent = path.parent().ok_or("Invalid config path")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let name = path
        .file_name()
        .ok_or("Invalid config path")?
        .to_os_string();
    let path = match std::fs::canonicalize(path) {
        Ok(real) => real,
        Err(_) => std::fs::canonicalize(parent)
            .map_err(|e| e.to_string())?
            .join(&name),
    };
    let parent = path.parent().ok_or("Invalid config path")?;
    let lock = {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(path.to_string_lossy().as_bytes());
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(std::env::temp_dir().join(format!("zptah-config-{}.lock", &hex[..32])))
            .map_err(|e| e.to_string())?
    };
    lock.lock().map_err(|e| e.to_string())?;
    for _ in 0..5 {
        let before = stamp(&path);
        let raw = if path.exists() {
            Some(std::fs::read_to_string(&path).map_err(|e| e.to_string())?)
        } else {
            None
        };
        let encoded = update(raw.as_deref())?;
        let temporary = parent.join(format!(
            ".{}.{}.tmp",
            name.to_string_lossy(),
            rand::random::<u128>()
        ));
        let result = (|| -> std::io::Result<bool> {
            use std::io::Write;
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&temporary)?;
            file.write_all(&encoded)?;
            file.sync_all()?;
            if keep_mode {
                if let Ok(meta) = std::fs::metadata(&path) {
                    std::fs::set_permissions(&temporary, meta.permissions())?;
                }
            }
            if stamp(&path) != before {
                return Ok(false);
            }
            std::fs::rename(&temporary, &path)?;
            Ok(true)
        })();
        match result {
            Ok(true) => return Ok(()),
            Ok(false) => {
                let _ = std::fs::remove_file(&temporary);
            }
            Err(e) => {
                let _ = std::fs::remove_file(&temporary);
                return Err(e.to_string());
            }
        }
    }
    Err("The config file keeps changing (is Claude running?). Close it and try again.".into())
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpConnection {
    pub provider: String,
    pub name: String,
    pub scope: String,
    pub config_path: String,
    pub transport: String,
    pub enabled: bool,
    /// How the server signs in. Only the kind, never a credential.
    pub auth: AuthKind,
}

pub fn mcp_discover(cwd: String) -> Result<Vec<McpConnection>, String> {
    mcp_discover_for(cwd, None, None)
}

/// [`mcp_discover`] where Claude's user and local servers come from `account`'s own config and
/// Codex's user servers from `codex_home` (the selected Codex account's `CODEX_HOME`).
pub fn mcp_discover_for(
    cwd: String,
    account: Option<&crate::accounts::Profile>,
    codex_home: Option<&Path>,
) -> Result<Vec<McpConnection>, String> {
    {
        let home = dirs_home().ok_or("Home directory not found")?;
        let project = expand_home(&cwd);
        let codex_home = codex_home
            .map(Path::to_path_buf)
            .or_else(|| std::env::var_os("CODEX_HOME").map(PathBuf::from));
        let desktop_config = claude_desktop_config(Path::new(&home));
        let opencode_config = std::env::var_os("OPENCODE_CONFIG").map(PathBuf::from);
        let claude = match account {
            Some(account) => config_file(account)?,
            None => Path::new(&home).join(".claude.json"),
        };
        let claude_dir = match account {
            Some(account) => account.directory(crate::provider::Kind::Claude)?,
            None => None,
        }
        .unwrap_or_else(|| Path::new(&home).join(".claude"));
        let mut connections = discover_in(
            Path::new(&home),
            &project,
            codex_home.as_deref(),
            &desktop_config,
            opencode_config.as_deref(),
            &claude,
        );
        connections.extend(plugin_servers(&claude_dir, Path::new(&home), &project));
        Ok(connections)
    }
}

/// The scope of a server that a Claude Code plugin provides. Such a server is read-only here:
/// it is managed with `/plugin`, not `claude mcp add/remove`.
pub const PLUGIN_SCOPE: &str = "plugin";

/// The plugin of a server named the way `claude mcp list` names plugin servers,
/// `plugin:<plugin>:<server>`.
pub fn plugin_of(name: &str) -> Option<&str> {
    let (plugin, server) = name.strip_prefix("plugin:")?.split_once(':')?;
    (!plugin.is_empty() && !server.is_empty()).then_some(plugin)
}

/// MCP servers from the Claude Code plugins enabled for `project` in the Claude config dir
/// `claude_dir`: each plugin's `.mcp.json` and the `mcpServers` of its `.claude-plugin/plugin.json`
/// (an object, a path to a JSON file, or a list of those). They are named
/// `plugin:<plugin>:<server>`, as `claude mcp list` reports them, and have the scope
/// [`PLUGIN_SCOPE`].
pub fn plugin_servers(claude_dir: &Path, home: &Path, project: &Path) -> Vec<McpConnection> {
    let mut connections: Vec<McpConnection> = Vec::new();
    for plugin in crate::skills::claude_plugins(claude_dir, home, project) {
        let root = &plugin.install_path;
        let mut sources: Vec<(PathBuf, Value)> = Vec::new();
        let dot_mcp = root.join(".mcp.json");
        if let Some(config) = read_json(&dot_mcp) {
            sources.push((dot_mcp, config));
        }
        let manifest = root.join(".claude-plugin/plugin.json");
        if let Some(declared) = read_json(&manifest).and_then(|m| m.get("mcpServers").cloned()) {
            let items = match declared {
                Value::Array(items) => items,
                other => vec![other],
            };
            for item in items {
                match item {
                    Value::String(relative) => {
                        let path = root.join(relative.trim_start_matches("./"));
                        // A path must stay inside the plugin.
                        if Path::new(&relative).is_relative()
                            && !relative.starts_with(['/', '\\'])
                            && !relative.split(['/', '\\']).any(|part| part == "..")
                        {
                            if let Some(config) = read_json(&path) {
                                sources.push((path, config));
                            }
                        }
                    }
                    object @ Value::Object(_) => sources.push((manifest.clone(), object)),
                    _ => {}
                }
            }
        }
        for (path, config) in sources {
            // Both `{"mcpServers": {...}}` and a bare map of servers are accepted.
            let servers = config.get("mcpServers").cloned().unwrap_or(config);
            let mut found = Vec::new();
            add_json_servers(&mut found, "claude", PLUGIN_SCOPE, &path, Some(&servers));
            for mut server in found {
                server.name = format!("plugin:{}:{}", plugin.name, server.name);
                if !connections.iter().any(|c| c.name == server.name) {
                    connections.push(server);
                }
            }
        }
    }
    connections.sort_by(|a, b| a.name.cmp(&b.name));
    connections
}

#[cfg(test)]
fn discover(
    home: &Path,
    project: &Path,
    codex_home_override: Option<&Path>,
    desktop_config: &Path,
    opencode_config: Option<&Path>,
) -> Vec<McpConnection> {
    discover_in(
        home,
        project,
        codex_home_override,
        desktop_config,
        opencode_config,
        &home.join(".claude.json"),
    )
}

fn discover_in(
    home: &Path,
    project: &Path,
    codex_home_override: Option<&Path>,
    desktop_config: &Path,
    opencode_config: Option<&Path>,
    claude: &Path,
) -> Vec<McpConnection> {
    let mut connections = Vec::new();
    if let Some(config) = read_json(claude) {
        add_json_servers(
            &mut connections,
            "claude",
            "user",
            claude,
            config.get("mcpServers"),
        );
        add_json_servers(
            &mut connections,
            "claude",
            "local",
            claude,
            config
                .get("projects")
                .and_then(|projects| project_entry(projects, project))
                .and_then(|entry| entry.get("mcpServers")),
        );
    }
    let cursor = home.join(".cursor/mcp.json");
    add_json_file(&mut connections, "cursor", "user", &cursor, "mcpServers");
    add_json_file(
        &mut connections,
        "claude_desktop",
        "user",
        desktop_config,
        "mcpServers",
    );

    let codex_home = codex_home_override
        .map(Path::to_path_buf)
        .unwrap_or_else(|| home.join(".codex"));
    add_toml_file(
        &mut connections,
        "codex",
        "user",
        &codex_home.join("config.toml"),
    );

    for file in ["opencode.json", "opencode.jsonc"] {
        add_json_file(
            &mut connections,
            "opencode",
            "user",
            &home.join(".config/opencode").join(file),
            "mcp",
        );
    }
    if let Some(custom) = opencode_config {
        add_json_file(&mut connections, "opencode", "user", custom, "mcp");
    }

    // Project configuration is inherited from parent directories. Stop at the
    // repository boundary so an unrelated parent project is not shown.
    for directory in project.ancestors() {
        if directory == home {
            break;
        }
        add_json_file(
            &mut connections,
            "claude",
            "project",
            &directory.join(".mcp.json"),
            "mcpServers",
        );
        add_json_file(
            &mut connections,
            "cursor",
            "project",
            &directory.join(".cursor/mcp.json"),
            "mcpServers",
        );
        add_toml_file(
            &mut connections,
            "codex",
            "project",
            &directory.join(".codex/config.toml"),
        );
        for file in [
            "opencode.json",
            "opencode.jsonc",
            ".opencode/opencode.json",
            ".opencode/opencode.jsonc",
        ] {
            add_json_file(
                &mut connections,
                "opencode",
                "project",
                &directory.join(file),
                "mcp",
            );
        }
        if directory.join(".git").exists() {
            break;
        }
    }
    connections.sort_by(|a, b| {
        (&a.provider, &a.name, &a.scope, &a.config_path).cmp(&(
            &b.provider,
            &b.name,
            &b.scope,
            &b.config_path,
        ))
    });
    connections
}

/// `projects[<folder>]`, keyed by the path as typed or, for a symlinked folder, its real path.
fn project_entry<'a>(projects: &'a Value, project: &Path) -> Option<&'a Value> {
    projects
        .get(project.to_string_lossy().as_ref())
        .or_else(|| {
            let real = std::fs::canonicalize(project).ok()?;
            projects.get(real.to_string_lossy().as_ref())
        })
}

fn add_json_file(
    connections: &mut Vec<McpConnection>,
    provider: &str,
    scope: &str,
    path: &Path,
    key: &str,
) {
    if let Some(config) = read_json(path) {
        add_json_servers(connections, provider, scope, path, config.get(key));
    }
}

fn add_json_servers(
    connections: &mut Vec<McpConnection>,
    provider: &str,
    scope: &str,
    path: &Path,
    servers: Option<&Value>,
) {
    // OpenCode 2.x nests the map under mcp.servers; older versions use mcp.
    // A server can itself be named "servers", so inspect the nested shape.
    let servers = servers.map(|value| {
        if provider == "opencode" {
            if let Some(nested) = value.get("servers").and_then(Value::as_object) {
                if nested.values().all(Value::is_object) {
                    return &value["servers"];
                }
            }
        }
        value
    });
    let Some(servers) = servers.and_then(Value::as_object) else {
        return;
    };
    for (name, config) in servers {
        if !config.is_object() {
            continue;
        }
        if provider == "opencode" && name == "timeout" && is_opencode_timeout_settings(config) {
            continue;
        }
        connections.push(McpConnection {
            provider: provider.into(),
            name: name.clone(),
            scope: scope.into(),
            config_path: path.to_string_lossy().into_owned(),
            transport: transport(config).into(),
            enabled: config.get("enabled").and_then(Value::as_bool) != Some(false)
                && config.get("disabled").and_then(Value::as_bool) != Some(true),
            auth: auth_kind(config),
        });
    }
}

fn add_toml_file(connections: &mut Vec<McpConnection>, provider: &str, scope: &str, path: &Path) {
    let Some(raw) = std::fs::read_to_string(path).ok() else {
        return;
    };
    let Some(config) = toml::from_str::<toml::Value>(&raw).ok() else {
        return;
    };
    let Some(servers) = config.get("mcp_servers").and_then(toml::Value::as_table) else {
        return;
    };
    for (name, entry) in servers {
        connections.push(McpConnection {
            provider: provider.into(),
            name: name.clone(),
            scope: scope.into(),
            config_path: path.to_string_lossy().into_owned(),
            transport: if entry.get("url").is_some() {
                "http"
            } else {
                "stdio"
            }
            .into(),
            enabled: entry.get("enabled").and_then(toml::Value::as_bool) != Some(false),
            auth: account::toml_auth_kind(entry),
        });
    }
}

fn transport(config: &Value) -> &str {
    config
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_else(|| {
            if config.get("url").is_some() {
                "http"
            } else {
                "stdio"
            }
        })
}

pub(crate) fn read_json(path: &Path) -> Option<Value> {
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw)
        .or_else(|_| serde_json::from_str(&strip_jsonc(&raw)))
        .ok()
}

/// Remove JSONC comments and trailing commas without touching quoted text.
fn strip_jsonc(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut clean = Vec::with_capacity(bytes.len());
    let mut index = 0;
    let mut quoted = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if quoted {
            clean.push(byte);
            if byte == b'\\' && index + 1 < bytes.len() {
                index += 1;
                clean.push(bytes[index]);
            } else if byte == b'"' {
                quoted = false;
            }
        } else if byte == b'"' {
            quoted = true;
            clean.push(byte);
        } else if byte == b'/' && bytes.get(index + 1) == Some(&b'/') {
            index += 2;
            while index < bytes.len() && bytes[index] != b'\n' {
                index += 1;
            }
            clean.push(b'\n');
        } else if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
            index += 2;
            while index + 1 < bytes.len() && !(bytes[index] == b'*' && bytes[index + 1] == b'/') {
                index += 1;
            }
            index = (index + 1).min(bytes.len() - 1);
        } else {
            clean.push(byte);
        }
        index += 1;
    }
    let mut result = Vec::with_capacity(clean.len());
    quoted = false;
    let mut escaped = false;
    for (index, byte) in clean.iter().enumerate() {
        if quoted {
            if escaped {
                escaped = false;
            } else if *byte == b'\\' {
                escaped = true;
            } else if *byte == b'"' {
                quoted = false;
            }
        } else if *byte == b'"' {
            quoted = true;
        }
        if !quoted
            && *byte == b','
            && clean[index + 1..]
                .iter()
                .find(|b| !b.is_ascii_whitespace())
                .is_some_and(|b| *b == b'}' || *b == b']')
        {
            continue;
        }
        result.push(*byte);
    }
    String::from_utf8(result).unwrap_or_default()
}

use std::time::Duration;
fn resolve_mcp_binary(provider: &str, path: Option<&str>) -> Result<PathBuf, String> {
    path.map(PathBuf::from)
        .or_else(|| crate::provider::resolve(crate::provider::Kind::from_id(provider)))
        .ok_or_else(|| format!("{provider} CLI not installed"))
}
fn mcp_command(
    binary: PathBuf,
    args: Vec<String>,
    cwd: String,
    timeout: Duration,
    account: Option<&crate::accounts::Profile>,
) -> Result<String, String> {
    mcp_command_stdin(binary, args, cwd, timeout, account, None)
}
fn mcp_command_stdin(
    binary: PathBuf,
    args: Vec<String>,
    cwd: String,
    timeout: Duration,
    account: Option<&crate::accounts::Profile>,
    stdin: Option<&[u8]>,
) -> Result<String, String> {
    let env = match account {
        Some(account) => account_env(account)?,
        None => crate::cli::Env::default(),
    };
    crate::cli::output_with(&binary, &args, &expand_home(&cwd), timeout, &env, stdin)
}
pub(crate) fn add_mcp_via_cli(
    provider: &str,
    scope: &str,
    cwd: &str,
    name: &str,
    config: &serde_json::Value,
    binary_path: Option<&str>,
    account: Option<&crate::accounts::Profile>,
) -> Result<(), String> {
    let (binary, args, json) = mcp_add_args(provider, scope, name, config, binary_path)?;
    mcp_command_stdin(
        binary,
        args,
        cwd.to_owned(),
        Duration::from_secs(30),
        account,
        Some(&json),
    )?;
    Ok(())
}

pub(crate) fn opencode_major_version(cwd: &str, binary_path: Option<&str>) -> Result<u32, String> {
    let binary = resolve_mcp_binary("opencode", binary_path)?;
    let version = mcp_command(
        binary,
        vec!["--version".into()],
        cwd.to_owned(),
        Duration::from_secs(10),
        None,
    )?;
    version
        .split_whitespace()
        .find_map(|part| {
            part.trim_start_matches('v')
                .split('.')
                .next()?
                .parse::<u32>()
                .ok()
        })
        .filter(|major| matches!(major, 1 | 2))
        .ok_or_else(|| format!("Unsupported OpenCode version: {version}"))
}

/// `claude mcp add-json <name> - --scope <scope>`, with the server JSON returned separately to go
/// through stdin: it may hold headers or env values with keys, and an argument list is readable by
/// every local process (`ps`) and lands in crash reports.
fn mcp_add_args(
    provider: &str,
    scope: &str,
    name: &str,
    config: &serde_json::Value,
    binary_path: Option<&str>,
) -> Result<(PathBuf, Vec<String>, Vec<u8>), String> {
    if provider != "claude" {
        return Err("Unsupported MCP provider".into());
    }
    if !matches!(scope, "local" | "project" | "user") {
        return Err("Invalid Claude MCP scope".into());
    }
    let binary = resolve_mcp_binary("claude", binary_path)?;
    let json = serde_json::to_vec(config).map_err(|e| e.to_string())?;
    let args = ["mcp", "add-json", name, "-", "--scope", scope]
        .map(String::from)
        .to_vec();
    Ok((binary, args, json))
}

/// Adds a server to Codex's `config.toml` as `[mcp_servers.<name>]`. Written directly (atomic,
/// 0600) rather than through `codex mcp add --env K=V`, so env values never reach an argument
/// list. Comments and other settings in the file are kept.
fn write_codex_server(path: &Path, name: &str, config: &Value) -> Result<(), String> {
    let entry = codex_server_table(config)?;
    write_config_file(
        path,
        |raw| {
            let mut doc: toml_edit::DocumentMut = raw
                .unwrap_or_default()
                .parse()
                // The parse error quotes the offending line, which may hold a secret.
                .map_err(|_| "Existing config.toml is invalid TOML".to_owned())?;
            let servers = doc
                .entry("mcp_servers")
                .or_insert_with(|| {
                    let mut table = toml_edit::Table::new();
                    table.set_implicit(true);
                    toml_edit::Item::Table(table)
                })
                .as_table_mut()
                .ok_or("Existing mcp_servers must be a table")?;
            if servers.contains_key(name) {
                return Err(format!("{name} is already configured in this file"));
            }
            servers.insert(name, toml_edit::Item::Table(entry.clone()));
            Ok(doc.to_string().into_bytes())
        },
        false,
    )
}

fn codex_server_table(config: &Value) -> Result<toml_edit::Table, String> {
    let object = config
        .as_object()
        .ok_or("Server configuration must be an object")?;
    let remote = object.get("url").and_then(Value::as_str);
    let allowed: &[&str] = if remote.is_some() {
        &["type", "url", "bearerTokenEnvVar"]
    } else {
        &["type", "command", "args", "env"]
    };
    if let Some(key) = object.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(format!(
            "codex add cannot preserve '{key}'; edit its config file instead"
        ));
    }
    let kind = object.get("type").and_then(Value::as_str);
    if remote.is_some() && !matches!(kind, None | Some("http") | Some("remote")) {
        return Err("codex supports HTTP URLs only".into());
    }
    if remote.is_none() && !matches!(kind, None | Some("stdio") | Some("local")) {
        return Err("Local server type must be stdio".into());
    }
    let mut table = toml_edit::Table::new();
    if let Some(url) = remote {
        let parsed = url::Url::parse(url).map_err(|_| "Invalid server URL")?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err("MCP URL must use HTTP or HTTPS".into());
        }
        table.insert("url", toml_edit::value(url));
        if let Some(var) = object.get("bearerTokenEnvVar").and_then(Value::as_str) {
            table.insert("bearer_token_env_var", toml_edit::value(var));
        }
        return Ok(table);
    }
    let command = object
        .get("command")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or("Local server needs a command")?;
    table.insert("command", toml_edit::value(command));
    if let Some(args) = object.get("args") {
        let mut array = toml_edit::Array::new();
        for arg in args.as_array().ok_or("args must be an array")? {
            array.push(arg.as_str().ok_or("args must contain strings")?);
        }
        table.insert("args", toml_edit::value(array));
    }
    if let Some(env) = object.get("env") {
        let mut env_table = toml_edit::Table::new();
        for (key, value) in env.as_object().ok_or("env must be an object")? {
            let value = value.as_str().ok_or("env values must be strings")?;
            env_table.insert(key, toml_edit::value(value));
        }
        table.insert("env", toml_edit::Item::Table(env_table));
    }
    Ok(table)
}

/// The command that signs in to an MCP server. For Claude it carries the environment of `account`
/// (the account the sessions use), so the sign-in lands in that account's secure storage. The caller
/// runs it on a pseudo-terminal, because the provider CLIs refuse to sign in without one. For Codex
/// the environment sets `CODEX_HOME` to `codex_home`, the selected Codex account's home.
pub fn login_command(
    cwd: &str,
    provider: &str,
    name: &str,
    account: Option<&crate::accounts::Profile>,
    codex_home: Option<&Path>,
) -> Result<LoginCommand, String> {
    if name.trim().is_empty() || name.chars().any(char::is_control) {
        return Err("Invalid MCP server name".into());
    }
    let action = match provider {
        "claude" | "codex" | "cursor" => "login",
        "opencode" => "auth",
        _ => return Err("Unsupported MCP provider".into()),
    };
    let env = login_env(provider, account, codex_home)?;
    Ok(LoginCommand {
        binary: resolve_mcp_binary(provider, None)?,
        args: vec!["mcp".into(), action.into(), name.into()],
        cwd: expand_home(cwd),
        env,
    })
}
fn login_env(
    provider: &str,
    account: Option<&crate::accounts::Profile>,
    codex_home: Option<&Path>,
) -> Result<crate::cli::Env, String> {
    Ok(match (provider, account, codex_home) {
        ("claude", Some(account), _) => account_env(account)?,
        ("codex", _, Some(home)) => crate::cli::Env {
            set: vec![("CODEX_HOME".into(), home.as_os_str().to_owned())],
            remove: Vec::new(),
        },
        _ => crate::cli::Env::default(),
    })
}
pub fn remove(
    cwd: &str,
    name: &str,
    scope: &str,
    account: Option<&crate::accounts::Profile>,
) -> Result<(), String> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err("Invalid MCP server name".into());
    }
    if !matches!(scope, "local" | "project" | "user") {
        return Err("Invalid MCP scope".into());
    }
    // `.mcp.json` is found in parent folders, and `claude mcp remove --scope project` edits the
    // one in its working directory, so run it in the folder that defines the server.
    let cwd = match (scope, dirs_home()) {
        ("project", Some(home)) => {
            project_dir_with_server(&expand_home(cwd), Path::new(&home), name)
                .map(|dir| dir.to_string_lossy().into_owned())
        }
        _ => None,
    }
    .unwrap_or_else(|| cwd.to_owned());
    mcp_command(
        resolve_mcp_binary("claude", None)?,
        vec![
            "mcp".into(),
            "remove".into(),
            name.into(),
            "--scope".into(),
            scope.into(),
        ],
        cwd,
        Duration::from_secs(30),
        account,
    )
    .map(|_| ())
}
pub fn claude_health(cwd: &str) -> Result<String, String> {
    claude_health_within(cwd, Duration::from_secs(30))
}

/// `claude mcp list` with a caller-chosen timeout.
pub fn claude_health_within(cwd: &str, timeout: Duration) -> Result<String, String> {
    mcp_command(
        resolve_mcp_binary("claude", None)?,
        vec!["mcp".into(), "list".into()],
        cwd.into(),
        timeout,
        None,
    )
}

/// `claude mcp list` that ends after `max` and never past `deadline`. The time left is measured
/// after the binary is resolved, because that can take seconds in a login shell. `account` is
/// the Claude account whose config the list reads; `None` is the CLI login.
pub fn claude_health_until(
    cwd: &str,
    max: Duration,
    deadline: std::time::Instant,
    account: Option<&crate::accounts::Profile>,
) -> Result<String, String> {
    let binary = resolve_mcp_binary("claude", None)?;
    let left = deadline.saturating_duration_since(std::time::Instant::now());
    let timeout = max.min(left);
    if timeout.is_zero() {
        return Err("No time left".into());
    }
    mcp_command(
        binary,
        vec!["mcp".into(), "list".into()],
        cwd.into(),
        timeout,
        account,
    )
}

/// Reads `claude mcp list` output into (server name, status) pairs. The status is one of
/// "Connected", "Needs authentication", "Needs approval" (a `.mcp.json` server waiting for the
/// user's approval), "Rejected", "Failed", "Disabled" or "Configured". Lines that do not
/// start with a plain server name or a plugin's `plugin:<plugin>:<server>` are skipped.
pub fn parse_claude_health(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let Some((name, detail)) = line.split_once(": ") else {
            continue;
        };
        let name = name.trim();
        // A plugin's server is `plugin:<plugin>:<server>`; its parts follow the plain rule.
        let plain = name
            .strip_prefix("plugin:")
            .filter(|_| plugin_of(name).is_some())
            .unwrap_or(name);
        if plain.is_empty()
            || !plain
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':'))
            || (plain.len() == name.len() && plain.contains(':'))
        {
            continue;
        }
        // Only the text after the last " - " is the status; before it are the command, arguments
        // or URL, which can hold any word.
        let lower = detail
            .rsplit_once(" - ")
            .map_or(String::new(), |(_, status)| status.to_lowercase());
        let status = if lower.contains("pending approval") {
            "Needs approval"
        } else if lower.contains("rejected") {
            "Rejected"
        } else if lower.contains("connected") {
            "Connected"
        } else if lower.contains("authentication") || lower.contains("needs auth") {
            "Needs authentication"
        } else if lower.contains("failed") {
            "Failed"
        } else if lower.contains("disabled") {
            "Disabled"
        } else {
            "Configured"
        };
        out.push((name.to_string(), status.to_string()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn local_servers_are_found_through_a_symlinked_folder() {
        let root = tempfile::tempdir().unwrap();
        let real = root.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let link = root.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let real = std::fs::canonicalize(&real).unwrap();
        let projects = serde_json::json!({
            real.to_string_lossy(): {"mcpServers": {"db": {}}}
        });
        assert!(project_entry(&projects, &link).is_some());
        assert!(project_entry(&projects, &root.path().join("other")).is_none());
    }

    #[test]
    fn login_command_rejects_bad_input_before_resolving_a_binary() {
        assert_eq!(
            login_command("/p", "claude", "bad\nname", None, None).unwrap_err(),
            "Invalid MCP server name"
        );
        assert_eq!(
            login_command("/p", "claude", " ", None, None).unwrap_err(),
            "Invalid MCP server name"
        );
        assert_eq!(
            login_command("/p", "nope", "x", None, None).unwrap_err(),
            "Unsupported MCP provider"
        );
    }

    /// An account config dir with three installed plugins: `docs-kit` (enabled, servers in
    /// `.mcp.json`), `tracker` (enabled, servers in `plugin.json` and a referenced file) and
    /// `muted` (disabled in the account's settings).
    fn plugin_fixture(root: &Path) -> (PathBuf, PathBuf, PathBuf) {
        let home = root.join("home");
        let account = root.join("provider-accounts/claude/work");
        let project = root.join("project");
        std::fs::create_dir_all(project.join(".git")).unwrap();
        let docs = account.join("plugins/cache/market/docs-kit/1.0.0");
        let tracker = account.join("plugins/cache/market/tracker/2.0.0");
        let muted = account.join("plugins/cache/market/muted/1.0.0");
        for dir in [&docs, &tracker, &muted] {
            std::fs::create_dir_all(dir.join(".claude-plugin")).unwrap();
        }
        let write = |path: PathBuf, value: Value| {
            std::fs::write(path, serde_json::to_string(&value).unwrap()).unwrap()
        };
        write(
            account.join("plugins/installed_plugins.json"),
            serde_json::json!({"version": 2, "plugins": {
                "docs-kit@market": [{"scope": "user", "installPath": docs}],
                "tracker@market": [{"scope": "user", "installPath": tracker}],
                "muted@market": [{"scope": "user", "installPath": muted}],
            }}),
        );
        write(
            account.join("settings.json"),
            serde_json::json!({"enabledPlugins": {"muted@market": false, "docs-kit@market": true}}),
        );
        write(
            docs.join(".mcp.json"),
            serde_json::json!({"mcpServers": {
                "search": {"type": "http", "url": "https://docs.example.invalid/mcp"},
                "local": {"command": "${CLAUDE_PLUGIN_ROOT}/bin/server"},
            }}),
        );
        write(
            tracker.join(".claude-plugin/plugin.json"),
            serde_json::json!({"name": "tracker", "mcpServers": [
                {"issues": {"type": "sse", "url": "https://tracker.example.invalid/sse"}},
                "./more.json",
                "../escape.json",
                "/etc/escape.json",
            ]}),
        );
        write(
            tracker.join("more.json"),
            serde_json::json!({"boards": {"url": "https://boards.example.invalid/mcp",
                "headers": {"Authorization": "Bearer ${BOARDS_KEY}"}}}),
        );
        write(
            tracker.parent().unwrap().join("escape.json"),
            serde_json::json!({"outside": {"command": "nope"}}),
        );
        write(
            muted.join(".mcp.json"),
            serde_json::json!({"hidden": {"command": "nope"}}),
        );
        (home, account, project)
    }

    #[test]
    fn lists_servers_of_the_enabled_plugins_of_an_account() {
        let root = tempfile::tempdir().unwrap();
        let (home, account, project) = plugin_fixture(root.path());
        let found = plugin_servers(&account, &home, &project);
        let names = found.iter().map(|c| c.name.as_str()).collect::<Vec<_>>();
        assert_eq!(
            names,
            [
                "plugin:docs-kit:local",
                "plugin:docs-kit:search",
                "plugin:tracker:boards",
                "plugin:tracker:issues",
            ]
        );
        let get = |n: &str| found.iter().find(|c| c.name == n).unwrap();
        assert!(found
            .iter()
            .all(|c| c.provider == "claude" && c.scope == PLUGIN_SCOPE));
        assert_eq!(get("plugin:docs-kit:search").transport, "http");
        assert_eq!(get("plugin:docs-kit:search").auth, AuthKind::Oauth);
        assert_eq!(get("plugin:docs-kit:local").transport, "stdio");
        assert_eq!(get("plugin:docs-kit:local").auth, AuthKind::None);
        assert_eq!(get("plugin:tracker:issues").transport, "sse");
        assert_eq!(get("plugin:tracker:boards").auth, AuthKind::Header);
        assert!(get("plugin:tracker:boards")
            .config_path
            .ends_with("more.json"));
        assert!(get("plugin:tracker:issues")
            .config_path
            .ends_with("plugin.json"));
        assert_eq!(plugin_of("plugin:tracker:issues"), Some("tracker"));
        assert_eq!(plugin_of("tracker"), None);
    }

    #[test]
    fn plugin_servers_follow_the_account_and_project_settings() {
        let root = tempfile::tempdir().unwrap();
        let (home, account, project) = plugin_fixture(root.path());
        // Another account's dir has no plugins.
        assert!(plugin_servers(&root.path().join("other"), &home, &project).is_empty());
        // Project settings outrank the account's settings.
        std::fs::create_dir_all(project.join(".claude")).unwrap();
        std::fs::write(
            project.join(".claude/settings.json"),
            r#"{"enabledPlugins": {"docs-kit@market": false, "muted@market": true}}"#,
        )
        .unwrap();
        let names = plugin_servers(&account, &home, &project)
            .into_iter()
            .map(|c| c.name)
            .collect::<Vec<_>>();
        assert!(names.contains(&"plugin:muted:hidden".to_string()));
        assert!(!names.iter().any(|n| n.starts_with("plugin:docs-kit:")));
    }

    #[test]
    fn keeps_plugin_rows_in_claude_health() {
        let text = "plugin:docs-kit:search: https://docs.example.invalid/mcp (HTTP) - ! Needs authentication\n\
            plugin:tracker:issues: https://t.example.invalid (SSE) - \u{2713} Connected\n\
            plugin::x: npx x - Connected\n\
            other:thing: npx y - Connected\n";
        let got = parse_claude_health(text);
        assert_eq!(
            got,
            [
                (
                    "plugin:docs-kit:search".to_string(),
                    "Needs authentication".to_string()
                ),
                ("plugin:tracker:issues".to_string(), "Connected".to_string()),
            ]
        );
    }

    #[test]
    fn parses_claude_health_statuses() {
        let text = "Checking MCP server health...\n\
            docs: https://x.example/mcp (HTTP) - \u{2713} Connected\n\
            linear: https://y.example (HTTP) - Needs authentication\n\
            broken: npx broken - \u{2717} Failed to connect\n\
            off: npx off - disabled\n\
            plain: npx plain\n\
            bad name: npx x - Connected\n";
        let got = parse_claude_health(text);
        let status = |n: &str| got.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
        assert_eq!(status("docs"), Some("Connected"));
        assert_eq!(status("linear"), Some("Needs authentication"));
        assert_eq!(status("broken"), Some("Failed"));
        assert_eq!(status("off"), Some("Disabled"));
        assert_eq!(status("plain"), Some("Configured"));
        assert_eq!(got.len(), 5);
    }

    #[test]
    fn the_status_is_read_only_after_the_last_separator() {
        let text = "a: npx srv --rejected --failed disabled - \u{2714} Connected\n\
            b: https://x.example/connected - ! Needs authentication\n\
            c: npx connected failed\n";
        let got = parse_claude_health(text);
        let status = |n: &str| got.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
        assert_eq!(status("a"), Some("Connected"));
        assert_eq!(status("b"), Some("Needs authentication"));
        assert_eq!(status("c"), Some("Configured"));
    }

    #[test]
    fn parses_pending_approval_and_rejected_project_servers() {
        let text = "supabase: https://x.example/mcp (HTTP) - \u{23f8} Pending approval (run `claude` to approve)\n\
            nope: npx nope - Rejected (see disabledMcpjsonServers in settings)\n\
            off: npx off - \u{2298} Disabled for this project\n\
            linear: https://y.example (HTTP) - ! Needs authentication\n\
            ok: https://z.example (HTTP) - \u{2714} Connected\n\
            plugin:context7:context7: https://c.example - ! Needs authentication\n";
        let got = parse_claude_health(text);
        let status = |n: &str| got.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
        assert_eq!(status("supabase"), Some("Needs approval"));
        assert_eq!(status("nope"), Some("Rejected"));
        assert_eq!(status("off"), Some("Disabled"));
        assert_eq!(status("linear"), Some("Needs authentication"));
        assert_eq!(status("ok"), Some("Connected"));
        assert_eq!(
            status("plugin:context7:context7"),
            Some("Needs authentication")
        );
        assert_eq!(got.len(), 6);
    }

    #[test]
    fn discovers_claude_servers_from_the_chosen_account_config() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let project = root.path().join("project");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(root.path().join(".git")).unwrap();
        std::fs::write(
            home.join(".claude.json"),
            r#"{"mcpServers":{"cli-only":{"type":"http","url":"https://a"}}}"#,
        )
        .unwrap();
        let account = root.path().join("acct.json");
        std::fs::write(
            &account,
            r#"{"mcpServers":{"mine":{"type":"http","url":"https://b","headers":{"Authorization":"secret"}},"local":{"command":"npx"}}}"#,
        )
        .unwrap();
        let found = discover_in(
            &home,
            &project,
            None,
            &root.path().join("desktop.json"),
            None,
            &account,
        );
        let summary: Vec<_> = found.iter().map(|c| (c.name.as_str(), c.auth)).collect();
        assert_eq!(
            summary,
            [("local", AuthKind::None), ("mine", AuthKind::Header)]
        );
        assert!(!serde_json::to_string(&found).unwrap().contains("secret"));
    }

    #[test]
    fn parses_single_server_from_standard_json() {
        let (name, server) = server_from_json(
            "claude",
            "",
            r#"{"mcpServers":{"docs":{"command":"npx","args":["server"]}}}"#,
        )
        .unwrap();
        assert_eq!(name, "docs");
        assert_eq!(server["command"], "npx");
        assert!(server_from_json(
            "claude",
            "",
            r#"{"mcpServers":{"one":{"command":"npx"},"two":{"command":"node"}}}"#
        )
        .is_err());
        assert!(server_from_json(
            "claude",
            "different",
            r#"{"mcpServers":{"docs":{"command":"npx"}}}"#
        )
        .is_err());
    }

    #[test]
    fn accepts_opencode_names_and_command_arrays() {
        let (name, server) = server_from_json(
            "opencode",
            "docs server",
            r#"{"type":"local","command":["npx","-y","server"]}"#,
        )
        .unwrap();
        assert_eq!(name, "docs server");
        assert_eq!(server["command"], "npx");
        assert_eq!(server["args"], serde_json::json!(["-y", "server"]));
        assert!(server_from_json("claude", "docs server", r#"{"command":"npx"}"#).is_err());
        assert!(server_from_json("opencode", "docs", r#"{"command":[]}"#).is_err());
    }

    #[test]
    fn writes_opencode_one_config_with_environment() {
        let root =
            std::env::temp_dir().join(format!("monocode-opencode-one-{}", rand::random::<u128>()));
        let path = root.join("opencode.jsonc");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(&path, "{\n // keep this setting\n \"theme\": \"dark\", \"mcp\": {\"existing\": {\"type\": \"remote\", \"url\": \"https://example.com\"},},\n}").unwrap();
        let (_, server) = server_from_json(
            "opencode",
            "docs",
            r#"{"type":"local","command":["npx","-y","docs"],"environment":{"TOKEN":"{env:DOCS_TOKEN}"},"enabled":true}"#,
        ).unwrap();
        write_opencode_server(&path, "docs", server, 1).unwrap();
        let config: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(config["theme"], "dark");
        assert_eq!(config["mcp"]["existing"]["url"], "https://example.com");
        assert_eq!(
            config["mcp"]["docs"]["command"],
            serde_json::json!(["npx", "-y", "docs"])
        );
        assert_eq!(
            config["mcp"]["docs"]["environment"]["TOKEN"],
            "{env:DOCS_TOKEN}"
        );
        assert_eq!(config["mcp"]["docs"]["enabled"], true);
        assert!(
            write_opencode_server(&path, "docs", serde_json::json!({"command":"npx"}), 1).is_err()
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn writes_opencode_two_config_and_normalizes_standard_env() {
        let root =
            std::env::temp_dir().join(format!("monocode-opencode-two-{}", rand::random::<u128>()));
        let path = root.join("opencode.json");
        let (_, server) = server_from_json(
            "opencode",
            "docs",
            r#"{"mcpServers":{"docs":{"command":"npx","args":["docs"],"env":{"TOKEN":"{env:DOCS_TOKEN}"},"enabled":false}}}"#,
        ).unwrap();
        write_opencode_server(&path, "docs", server, 2).unwrap();
        let config: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            config["mcp"]["servers"]["docs"]["command"],
            serde_json::json!(["npx", "docs"])
        );
        assert_eq!(
            config["mcp"]["servers"]["docs"]["environment"]["TOKEN"],
            "{env:DOCS_TOKEN}"
        );
        assert_eq!(config["mcp"]["servers"]["docs"]["disabled"], true);
        assert!(config["mcp"]["docs"].is_null());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn adds_opencode_two_server_without_changing_existing_timeouts_or_servers() {
        let root = std::env::temp_dir().join(format!(
            "monocode-opencode-timeout-{}",
            rand::random::<u128>()
        ));
        let path = root.join("opencode.json");
        std::fs::create_dir_all(&root).unwrap();
        let original = serde_json::json!({
            "mcp": {
                "timeout": {"startup": 45000, "catalog": 30000, "execution": 600000},
                "servers": {
                    "existing": {"type": "local", "command": ["node", "server.js"]}
                }
            }
        });
        std::fs::write(&path, serde_json::to_vec(&original).unwrap()).unwrap();

        let result = write_opencode_server(
            &path,
            "docs",
            serde_json::json!({"url": "https://example.com/mcp"}),
            2,
        );
        let config: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        std::fs::remove_dir_all(root).unwrap();

        result.unwrap();
        assert_eq!(config["mcp"]["timeout"], original["mcp"]["timeout"]);
        assert_eq!(
            config["mcp"]["servers"]["existing"],
            original["mcp"]["servers"]["existing"]
        );
        assert_eq!(
            config["mcp"]["servers"]["docs"],
            serde_json::json!({"type": "remote", "url": "https://example.com/mcp"})
        );
    }

    #[test]
    fn rejects_legacy_server_named_timeout_without_changing_config() {
        for server in [
            serde_json::json!({"type": "remote", "url": "https://old.example/mcp"}),
            serde_json::json!({"type": "local", "command": ["node", "server.js"]}),
        ] {
            let root = std::env::temp_dir().join(format!(
                "monocode-opencode-legacy-timeout-{}",
                rand::random::<u128>()
            ));
            let path = root.join("opencode.json");
            std::fs::create_dir_all(&root).unwrap();
            let original = serde_json::to_vec(&serde_json::json!({
                "mcp": {"timeout": server}
            }))
            .unwrap();
            std::fs::write(&path, &original).unwrap();

            let result = write_opencode_server(
                &path,
                "timeout",
                serde_json::json!({"url": "https://new.example/mcp"}),
                2,
            );
            let contents = std::fs::read(&path).unwrap();
            std::fs::remove_dir_all(root).unwrap();

            assert_eq!(
                result,
                Err("Existing OpenCode config uses the 1.x MCP layout".into())
            );
            assert_eq!(contents, original);
        }
    }

    #[test]
    fn adds_opencode_two_server_with_timeouts_and_no_existing_servers_map() {
        for timeout in [
            serde_json::json!({"startup": 45000, "catalog": 30000, "execution": 600000}),
            serde_json::json!({"catalog": 30000.0}),
            serde_json::json!({}),
        ] {
            let root = std::env::temp_dir().join(format!(
                "monocode-opencode-timeout-only-{}",
                rand::random::<u128>()
            ));
            let path = root.join("opencode.json");
            std::fs::create_dir_all(&root).unwrap();
            std::fs::write(
                &path,
                serde_json::to_vec(&serde_json::json!({"mcp": {"timeout": timeout}})).unwrap(),
            )
            .unwrap();

            let result = write_opencode_server(
                &path,
                "docs",
                serde_json::json!({"url": "https://example.com/mcp"}),
                2,
            );
            let config: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            std::fs::remove_dir_all(root).unwrap();

            result.unwrap();
            assert_eq!(config["mcp"]["timeout"], timeout);
            assert_eq!(
                config["mcp"]["servers"]["docs"],
                serde_json::json!({"type": "remote", "url": "https://example.com/mcp"})
            );
        }
    }

    #[test]
    fn chooses_existing_opencode_jsonc_and_custom_user_config() {
        let root =
            std::env::temp_dir().join(format!("monocode-opencode-path-{}", rand::random::<u128>()));
        let home = root.join("home");
        let project = root.join("project");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("opencode.jsonc"), "{}").unwrap();
        assert_eq!(
            opencode_config_path(&home, &project, "project", None),
            project.join("opencode.jsonc")
        );
        std::fs::remove_file(project.join("opencode.jsonc")).unwrap();
        std::fs::create_dir_all(project.join(".opencode")).unwrap();
        std::fs::write(project.join(".opencode/opencode.jsonc"), "{}").unwrap();
        assert_eq!(
            opencode_config_path(&home, &project, "project", None),
            project.join(".opencode/opencode.jsonc")
        );
        let custom = root.join("custom.jsonc");
        assert_eq!(
            opencode_config_path(&home, &project, "user", Some(&custom)),
            custom
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn concurrent_additions_keep_every_server() {
        let root =
            std::env::temp_dir().join(format!("monocode-mcp-lock-{}", rand::random::<u128>()));
        let path = root.join(".cursor/mcp.json");
        std::thread::scope(|scope| {
            for index in 0..8 {
                let path = path.clone();
                scope.spawn(move || {
                    write_json_server(
                        &path,
                        &format!("server-{index}"),
                        serde_json::json!({"command":"npx"}),
                    )
                    .unwrap();
                });
            }
        });
        let value: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(value["mcpServers"].as_object().unwrap().len(), 8);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn replacing_config_restricts_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let root =
            std::env::temp_dir().join(format!("monocode-mcp-mode-{}", rand::random::<u128>()));
        let path = root.join("mcp.json");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(&path, r#"{"mcpServers":{}}"#).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_json_server(&path, "new", serde_json::json!({"command":"npx"})).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn writes_server_without_discarding_other_configuration() {
        let root =
            std::env::temp_dir().join(format!("monocode-mcp-write-{}", rand::random::<u128>()));
        let path = root.join(".cursor/mcp.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            r#"{"otherSetting":true,"mcpServers":{"existing":{"command":"node"}}}"#,
        )
        .unwrap();
        write_json_server(&path, "new", serde_json::json!({"command":"npx"})).unwrap();
        let value: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(value["otherSetting"], true);
        assert_eq!(value["mcpServers"]["existing"]["command"], "node");
        assert_eq!(value["mcpServers"]["new"]["command"], "npx");
        assert!(write_json_server(&path, "new", serde_json::json!({"command":"npx"})).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn adds_to_existing_cursor_jsonc() {
        let root =
            std::env::temp_dir().join(format!("monocode-mcp-jsonc-{}", rand::random::<u128>()));
        let path = root.join(".cursor/mcp.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            "{\n // existing server\n \"mcpServers\": {\"old\": {\"command\": \"node\",},},\n}",
        )
        .unwrap();
        write_json_server(&path, "new", serde_json::json!({"command":"npx"})).unwrap();
        let value: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(value["mcpServers"]["old"]["command"], "node");
        assert_eq!(value["mcpServers"]["new"]["command"], "npx");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn jsonc_preserves_urls_and_removes_comments_and_trailing_commas() {
        let input = r#"{"mcp":{"servers":{"docs":{"url":"https://example.com/mcp",},},}, // comment
        }"#;
        let value: Value = serde_json::from_str(&strip_jsonc(input)).unwrap();
        assert_eq!(
            value["mcp"]["servers"]["docs"]["url"],
            "https://example.com/mcp"
        );
    }

    #[test]
    fn discovers_provider_configs_without_exposing_credentials() {
        let root = std::env::temp_dir().join(format!("monocode-mcp-{}", rand::random::<u128>()));
        let home = root.join("home");
        let project = root.join("project");
        std::fs::create_dir_all(home.join(".cursor")).unwrap();
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        std::fs::create_dir_all(home.join(".config/opencode")).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        // Stop the ancestor walk inside the fixture so real user configs (which
        // live in ancestors of the temp dir on a dev machine) are never read.
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(home.join(".claude.json"), r#"{"mcpServers":{"one":{"type":"http","url":"https://example.com","headers":{"Authorization":"secret"}}}}"#).unwrap();
        std::fs::write(
            home.join(".cursor/mcp.json"),
            r#"{"mcpServers":{"two":{"command":"npx"}}}"#,
        )
        .unwrap();
        let desktop = root.join("claude_desktop_config.json");
        std::fs::create_dir_all(desktop.parent().unwrap()).unwrap();
        std::fs::write(&desktop, r#"{"mcpServers":{"desktop":{"command":"npx"}}}"#).unwrap();
        std::fs::write(
            home.join(".codex/config.toml"),
            "[mcp_servers.three]\nurl = 'https://example.com'\n",
        )
        .unwrap();
        let codex_raw = std::fs::read_to_string(home.join(".codex/config.toml")).unwrap();
        let codex_config: toml::Value = toml::from_str(&codex_raw).unwrap();
        assert!(codex_config.get("mcp_servers").is_some());
        std::fs::write(home.join(".config/opencode/opencode.jsonc"), "{\"mcp\": {\"servers\": {\"four\": {\"type\": \"remote\", \"url\": \"https://example.com\",},},}}").unwrap();
        let found = discover(&home, &project, None, &desktop, None);
        let names: Vec<_> = found
            .iter()
            .map(|entry| (entry.provider.as_str(), entry.name.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("claude", "one"),
                ("claude_desktop", "desktop"),
                ("codex", "three"),
                ("cursor", "two"),
                ("opencode", "four")
            ]
        );
        assert!(!serde_json::to_string(&found).unwrap().contains("secret"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn discovery_preserves_disabled_servers_across_opencode_versions() {
        for servers in [
            serde_json::json!({
                "off": {"type":"local", "command":["node"], "enabled":false},
                "on": {"type":"local", "command":["node"]}
            }),
            serde_json::json!({"servers": {
                "off": {"type":"local", "command":["node"], "disabled":true},
                "on": {"type":"local", "command":["node"], "disabled":false}
            }}),
        ] {
            let mut found = Vec::new();
            add_json_servers(
                &mut found,
                "opencode",
                "project",
                Path::new("opencode.json"),
                Some(&servers),
            );
            assert_eq!(found.len(), 2);
            assert!(
                !found
                    .iter()
                    .find(|server| server.name == "off")
                    .unwrap()
                    .enabled
            );
            assert!(
                found
                    .iter()
                    .find(|server| server.name == "on")
                    .unwrap()
                    .enabled
            );
        }
    }

    #[test]
    fn discovery_does_not_treat_opencode_timeouts_as_servers() {
        for timeouts in [
            serde_json::json!({}),
            serde_json::json!({"startup":45000}),
            serde_json::json!({"startup":45000,"catalog":60000,"execution":60000}),
        ] {
            let mut found = Vec::new();
            add_json_servers(
                &mut found,
                "opencode",
                "project",
                Path::new("opencode.json"),
                Some(&serde_json::json!({"timeout":timeouts})),
            );
            assert!(found.is_empty());
        }
        let mut found = Vec::new();
        add_json_servers(
            &mut found,
            "opencode",
            "project",
            Path::new("opencode.json"),
            Some(&serde_json::json!({"timeout":{"type":"local","command":["node"]}})),
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "timeout");
    }

    #[test]
    fn discovery_preserves_codex_enablement() {
        let root =
            std::env::temp_dir().join(format!("monocode-mcp-enabled-{}", rand::random::<u128>()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("config.toml");
        std::fs::write(
            &path,
            "[mcp_servers.off]\ncommand = 'node'\nenabled = false\n[mcp_servers.on]\ncommand = 'node'\n",
        ).unwrap();
        let mut found = Vec::new();
        add_toml_file(&mut found, "codex", "user", &path);
        assert_eq!(found.len(), 2);
        assert!(
            !found
                .iter()
                .find(|server| server.name == "off")
                .unwrap()
                .enabled
        );
        assert!(
            found
                .iter()
                .find(|server| server.name == "on")
                .unwrap()
                .enabled
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn does_not_duplicate_home_configs_or_hide_a_server_named_servers() {
        let root = std::env::temp_dir().join(format!("monocode-mcp-{}", rand::random::<u128>()));
        let project = root.join("work/notes");
        std::fs::create_dir_all(root.join(".cursor")).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(
            root.join(".cursor/mcp.json"),
            r#"{"mcpServers":{"servers":{"command":"npx"},"docs":{"command":"node"}}}"#,
        )
        .unwrap();
        let found = discover(&root, &project, None, &root.join("desktop.json"), None);
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|server| server.scope == "user"));
        assert!(found.iter().any(|server| server.name == "servers"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn claude_add_keeps_the_server_json_off_the_argument_list() {
        let config = serde_json::json!({
            "type": "http",
            "url": "https://mcp.example.test/mcp",
            "headers": {"Authorization": "Bearer fake-test-value"}
        });
        let (_, args, stdin) =
            mcp_add_args("claude", "user", "demo", &config, Some("/bin/true")).unwrap();
        assert_eq!(args, ["mcp", "add-json", "demo", "-", "--scope", "user"]);
        assert!(args.iter().all(|arg| !arg.contains("fake-test-value")));
        let sent: Value = serde_json::from_slice(&stdin).unwrap();
        assert_eq!(sent, config);
        assert!(mcp_add_args("claude", "bogus", "demo", &config, Some("/bin/true")).is_err());
        assert!(mcp_add_args("codex", "user", "demo", &config, Some("/bin/true")).is_err());
    }

    #[test]
    fn codex_add_writes_config_toml_and_keeps_existing_content() {
        let root =
            std::env::temp_dir().join(format!("monocode-codex-add-{}", rand::random::<u128>()));
        let path = root.join("config.toml");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            &path,
            "# my settings\nmodel = \"o3\"\n\n[mcp_servers.old]\ncommand = \"old\"\n",
        )
        .unwrap();
        write_codex_server(
            &path,
            "local",
            &serde_json::json!({
                "command": "npx",
                "args": ["-y", "pkg"],
                "env": {"API_KEY": "fake-test-value"}
            }),
        )
        .unwrap();
        write_codex_server(
            &path,
            "remote",
            &serde_json::json!({"url": "https://mcp.example.test", "bearerTokenEnvVar": "TOKEN_VAR"}),
        )
        .unwrap();
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("# my settings"));
        let parsed: toml::Value = toml::from_str(&raw).unwrap();
        assert_eq!(parsed["model"].as_str(), Some("o3"));
        let servers = &parsed["mcp_servers"];
        assert_eq!(servers["old"]["command"].as_str(), Some("old"));
        assert_eq!(servers["local"]["command"].as_str(), Some("npx"));
        assert_eq!(servers["local"]["args"][1].as_str(), Some("pkg"));
        assert_eq!(
            servers["local"]["env"]["API_KEY"].as_str(),
            Some("fake-test-value")
        );
        assert_eq!(
            servers["remote"]["url"].as_str(),
            Some("https://mcp.example.test")
        );
        assert_eq!(
            servers["remote"]["bearer_token_env_var"].as_str(),
            Some("TOKEN_VAR")
        );
        let mut found = Vec::new();
        add_toml_file(&mut found, "codex", "user", &path);
        assert_eq!(found.len(), 3);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn codex_add_rejects_duplicates_and_unsupported_fields_without_writing() {
        let root =
            std::env::temp_dir().join(format!("monocode-codex-bad-{}", rand::random::<u128>()));
        let path = root.join("config.toml");
        std::fs::create_dir_all(&root).unwrap();
        let original = "[mcp_servers.same]\ncommand = \"x\"\n";
        std::fs::write(&path, original).unwrap();
        assert!(write_codex_server(&path, "same", &serde_json::json!({"command": "y"})).is_err());
        assert!(write_codex_server(
            &path,
            "other",
            &serde_json::json!({"url": "https://a.test", "headers": {"A": "b"}})
        )
        .is_err());
        assert!(
            write_codex_server(&path, "other", &serde_json::json!({"url": "ftp://a.test"}))
                .is_err()
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        let leftovers = std::fs::read_dir(&root).unwrap().count();
        assert_eq!(leftovers, 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn codex_add_and_discovery_use_the_given_account_home() {
        let base =
            std::env::temp_dir().join(format!("monocode-codex-home-{}", rand::random::<u128>()));
        let project = base.join("project");
        let account = base.join("provider-accounts/codex/work");
        std::fs::create_dir_all(&project).unwrap();
        let cwd = project.to_string_lossy().into_owned();
        mcp_add_for(
            cwd.clone(),
            "codex".into(),
            "user".into(),
            "fixture-server".into(),
            r#"{"command":"true"}"#.into(),
            None,
            Some(&account),
        )
        .unwrap();
        assert!(account.join("config.toml").is_file());
        let found = mcp_discover_for(cwd, None, Some(&account)).unwrap();
        let names: Vec<_> = found
            .iter()
            .filter(|c| c.provider == "codex" && c.scope == "user")
            .map(|c| (c.name.as_str(), c.config_path.as_str()))
            .collect();
        assert_eq!(
            names,
            vec![(
                "fixture-server",
                account.join("config.toml").to_str().unwrap()
            )]
        );
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn codex_sign_in_runs_with_the_account_home() {
        let home = Path::new("/fixture/provider-accounts/codex/work");
        let env = login_env("codex", None, Some(home)).unwrap();
        assert_eq!(
            env.set,
            vec![("CODEX_HOME".to_owned(), home.as_os_str().to_owned())]
        );
        assert!(env.remove.is_empty());
        assert_eq!(
            login_env("codex", None, None).unwrap(),
            crate::cli::Env::default()
        );
        assert_eq!(
            login_env("cursor", None, Some(home)).unwrap(),
            crate::cli::Env::default()
        );
    }
}
