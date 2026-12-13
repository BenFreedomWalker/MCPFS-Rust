use serde_json::{json, Map, Value};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const PROTOCOL_VERSION: &str = "2024-11-05";
pub const DEFAULT_MAX_READ_BYTES: u64 = 2 * 1024 * 1024;
pub const DEFAULT_MAX_WRITE_BYTES: u64 = 2 * 1024 * 1024;
pub const DEFAULT_MAX_SEARCH_RESULTS: usize = 200;

#[derive(Clone, Debug)]
pub struct ServerConfig {
    pub roots: Vec<PathBuf>,
    pub max_read_bytes: u64,
    pub max_write_bytes: u64,
    pub max_search_results: usize,
}

impl ServerConfig {
    pub fn new(roots: Vec<PathBuf>) -> Result<Self, String> {
        if roots.is_empty() {
            return Err("at least one workspace root is required".into());
        }
        let mut canonical = Vec::new();
        for root in roots {
            fs::create_dir_all(&root)
                .map_err(|e| format!("cannot create workspace root {}: {e}", root.display()))?;
            let root = fs::canonicalize(&root)
                .map_err(|e| format!("cannot canonicalize workspace root: {e}"))?;
            if !root.is_dir() {
                return Err(format!("workspace root is not a directory: {}", root.display()));
            }
            if !canonical.contains(&root) {
                canonical.push(root);
            }
        }
        Ok(Self {
            roots: canonical,
            max_read_bytes: DEFAULT_MAX_READ_BYTES,
            max_write_bytes: DEFAULT_MAX_WRITE_BYTES,
            max_search_results: DEFAULT_MAX_SEARCH_RESULTS,
        })
    }

    pub fn from_env() -> Result<Self, String> {
        let raw = std::env::var_os("MCPFS_ROOTS");
        let roots = match raw {
            Some(value) => std::env::split_paths(&value).collect::<Vec<_>>(),
            None => vec![std::env::current_dir().map_err(|e| e.to_string())?],
        };
        Self::new(roots)
    }
}

fn err(message: impl Into<String>) -> Value {
    json!({"isError": true, "content": [{"type":"text","text":message.into()}]})
}
fn ok_text(message: impl Into<String>) -> Value {
    json!({"content": [{"type":"text","text":message.into()}]})
}
fn arg_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key).and_then(Value::as_str).ok_or_else(|| format!("missing or invalid string argument: {key}"))
}
fn arg_bool(args: &Value, key: &str, default: bool) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(default)
}
fn arg_usize(args: &Value, key: &str, default: usize) -> usize {
    args.get(key).and_then(Value::as_u64).map(|v| v as usize).unwrap_or(default)
}
fn root_for<'a>(cfg: &'a ServerConfig, args: &Value) -> Result<&'a PathBuf, String> {
    let index = args.get("root_index").and_then(Value::as_u64).unwrap_or(0) as usize;
    cfg.roots.get(index).ok_or_else(|| format!("root_index {index} does not exist"))
}
fn clean_relative(input: &str) -> Result<PathBuf, String> {
    if input.trim().is_empty() {
        return Err("path must not be empty".into());
    }
    let p = Path::new(input);
    if p.is_absolute() || p.components().any(|c| matches!(c, Component::Prefix(_) | Component::RootDir)) {
        return Err("absolute paths are not allowed; use a path relative to the workspace root".into());
    }
    if p.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("parent-directory components (..) are not allowed".into());
    }
    Ok(p.to_path_buf())
}
fn resolve(cfg: &ServerConfig, args: &Value, key: &str, allow_missing_leaf: bool) -> Result<PathBuf, String> {
    let root = root_for(cfg, args)?;
    let relative = clean_relative(arg_str(args, key)?)?;
    let joined = root.join(relative);
    let checked = if joined.exists() {
        fs::canonicalize(&joined).map_err(|e| format!("cannot resolve path: {e}"))?
    } else if allow_missing_leaf {
        // Resolve the nearest existing ancestor first. This permits recursive
        // directory creation while still detecting symlink escapes in ancestors.
        let mut ancestor = joined.as_path();
        let mut missing = Vec::new();
        while !ancestor.exists() {
            let component = ancestor.file_name().ok_or("path has no existing ancestor")?;
            missing.push(component.to_os_string());
            ancestor = ancestor.parent().ok_or("path has no existing ancestor")?;
        }
        let mut candidate = fs::canonicalize(ancestor)
            .map_err(|e| format!("cannot resolve existing ancestor: {e}"))?;
        for component in missing.iter().rev() {
            candidate.push(component);
        }
        candidate
    } else {
        return Err("path does not exist".into());
    };
    if !checked.starts_with(root) {
        return Err("path escapes the configured workspace root".into());
    }
    Ok(checked)
}
fn ensure_destructive(args: &Value) -> Result<(), String> {
    if !arg_bool(args, "allow_destructive", false) {
        return Err("operation requires allow_destructive=true".into());
    }
    Ok(())
}
fn metadata_json(path: &Path) -> Result<Value, String> {
    let m = fs::metadata(path).map_err(|e| format!("metadata failed: {e}"))?;
    let modified = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs());
    Ok(json!({
        "path": path.to_string_lossy(),
        "kind": if m.is_dir() {"directory"} else if m.is_file() {"file"} else {"other"},
        "size_bytes": m.len(),
        "readonly": m.permissions().readonly(),
        "modified_unix_seconds": modified
    }))
}
fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("target has no parent directory")?;
    let name = path.file_name().ok_or("target has no filename")?.to_string_lossy();
    let mut temp = None;
    for attempt in 0..32u32 {
        let candidate = parent.join(format!(".{name}.mcpfs-temp-{}-{attempt}", std::process::id()));
        match OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(mut file) => {
                file.write_all(bytes).map_err(|e| format!("temporary write failed: {e}"))?;
                file.sync_all().map_err(|e| format!("temporary flush failed: {e}"))?;
                temp = Some(candidate);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("cannot create temporary file: {e}")),
        }
    }
    let temp = temp.ok_or("could not allocate a temporary filename")?;
    if path.exists() {
        #[cfg(windows)]
        fs::remove_file(path).map_err(|e| { let _ = fs::remove_file(&temp); format!("cannot replace existing file on Windows: {e}") })?;
    }
    if let Err(e) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(format!("atomic rename failed: {e}"));
    }
    if let Ok(dir) = File::open(parent) { let _ = dir.sync_all(); }
    Ok(())
}
fn read_text(path: &Path, max: u64) -> Result<String, String> {
    let m = fs::metadata(path).map_err(|e| format!("metadata failed: {e}"))?;
    if !m.is_file() { return Err("path is not a regular file".into()); }
    if m.len() > max { return Err(format!("file exceeds read limit ({max} bytes)")); }
    let mut bytes = Vec::with_capacity(m.len() as usize);
    File::open(path).map_err(|e| format!("open failed: {e}"))?
        .take(max + 1).read_to_end(&mut bytes).map_err(|e| format!("read failed: {e}"))?;
    if bytes.len() as u64 > max { return Err(format!("file exceeds read limit ({max} bytes)")); }
    String::from_utf8(bytes).map_err(|_| "file is not valid UTF-8; binary files are not supported by read_file".into())
}

pub fn tool_definitions() -> Value {
    let path = json!({"type":"string","description":"Path relative to the selected workspace root"});
    let root = json!({"type":"integer","minimum":0,"description":"Workspace root index; defaults to 0"});
    let destructive = json!({"type":"boolean","description":"Must be true to authorize destructive operations"});
    json!([
      {"name":"list_directory","description":"List entries in a workspace directory, sorted by name.","inputSchema":{"type":"object","properties":{"path":path,"root_index":root,"include_hidden":{"type":"boolean"}},"required":["path"]}},
      {"name":"read_file","description":"Read a UTF-8 text file within the workspace.","inputSchema":{"type":"object","properties":{"path":path,"root_index":root},"required":["path"]}},
      {"name":"write_file","description":"Create or replace a UTF-8 text file using a temporary-file write.","inputSchema":{"type":"object","properties":{"path":path,"content":{"type":"string"},"root_index":root,"create_parents":{"type":"boolean"}},"required":["path","content"]}},
      {"name":"create_file","description":"Create a new file without overwriting an existing file.","inputSchema":{"type":"object","properties":{"path":path,"content":{"type":"string"},"root_index":root,"create_parents":{"type":"boolean"}},"required":["path"]}},
      {"name":"edit_file","description":"Replace one exact occurrence of text in a UTF-8 file.","inputSchema":{"type":"object","properties":{"path":path,"old_text":{"type":"string"},"new_text":{"type":"string"},"root_index":root},"required":["path","old_text","new_text"]}},
      {"name":"delete_file","description":"Delete a file. Requires allow_destructive=true; supports dry_run.","inputSchema":{"type":"object","properties":{"path":path,"root_index":root,"allow_destructive":destructive,"dry_run":{"type":"boolean"}},"required":["path"]}},
      {"name":"create_directory","description":"Create a directory, optionally including parents.","inputSchema":{"type":"object","properties":{"path":path,"root_index":root,"recursive":{"type":"boolean"}},"required":["path"]}},
      {"name":"move_path","description":"Move or rename a file or directory. Requires allow_destructive=true.","inputSchema":{"type":"object","properties":{"source":path,"destination":path,"root_index":root,"allow_destructive":destructive,"dry_run":{"type":"boolean"}},"required":["source","destination"]}},
      {"name":"copy_file","description":"Copy a file. Does not overwrite an existing destination.","inputSchema":{"type":"object","properties":{"source":path,"destination":path,"root_index":root},"required":["source","destination"]}},
      {"name":"search_files","description":"Search filenames recursively; bounded by max_results.","inputSchema":{"type":"object","properties":{"path":path,"query":{"type":"string"},"root_index":root,"max_results":{"type":"integer"}},"required":["path","query"]}},
      {"name":"search_content","description":"Search UTF-8 file contents recursively; binary and oversized files are skipped.","inputSchema":{"type":"object","properties":{"path":path,"query":{"type":"string"},"root_index":root,"max_results":{"type":"integer"}},"required":["path","query"]}},
      {"name":"get_metadata","description":"Return basic metadata for a workspace file or directory.","inputSchema":{"type":"object","properties":{"path":path,"root_index":root},"required":["path"]}}
    ])
}

pub fn call_tool(cfg: &ServerConfig, name: &str, args: &Value) -> Value {
    let result: Result<Value, String> = (|| {
        match name {
            "list_directory" => {
                let p = resolve(cfg,args,"path",false)?;
                if !p.is_dir() { return Err("path is not a directory".into()); }
                let hidden = arg_bool(args,"include_hidden",false);
                let mut entries = Vec::new();
                for item in fs::read_dir(&p).map_err(|e| format!("directory read failed: {e}"))? {
                    let item = item.map_err(|e| e.to_string())?;
                    let name = item.file_name().to_string_lossy().to_string();
                    if !hidden && name.starts_with('.') { continue; }
                    let child = item.path();
                    let meta = fs::symlink_metadata(&child).map_err(|e| e.to_string())?;
                    entries.push(json!({"name":name,"kind":if meta.file_type().is_symlink() {"symlink"} else if meta.is_dir() {"directory"} else if meta.is_file() {"file"} else {"other"},"size_bytes":meta.len()}));
                }
                entries.sort_by(|a,b| a["name"].as_str().cmp(&b["name"].as_str()));
                Ok(json!({"path":arg_str(args,"path")?,"entries":entries}))
            }
            "read_file" => {
                let p = resolve(cfg,args,"path",false)?;
                Ok(json!({"path":arg_str(args,"path")?,"content":read_text(&p,cfg.max_read_bytes)?}))
            }
            "write_file" | "create_file" => {
                let p = resolve(cfg,args,"path",true)?;
                let content = arg_str(args,"content").unwrap_or("");
                if content.len() as u64 > cfg.max_write_bytes { return Err(format!("content exceeds write limit ({} bytes)",cfg.max_write_bytes)); }
                if arg_bool(args,"create_parents",false) {
                    let root = root_for(cfg,args)?;
                    let rel = clean_relative(arg_str(args,"path")?)?;
                    let parent = root.join(rel).parent().ok_or("path has no parent")?.to_path_buf();
                    fs::create_dir_all(parent).map_err(|e| format!("cannot create parent directories: {e}"))?;
                }
                let p = resolve(cfg,args,"path",true)?;
                if name == "create_file" {
                    let mut f = OpenOptions::new().write(true).create_new(true).open(&p)
                        .map_err(|e| format!("create failed (file may already exist): {e}"))?;
                    f.write_all(content.as_bytes()).map_err(|e| format!("write failed: {e}"))?;
                } else { atomic_write(&p,content.as_bytes())?; }
                Ok(json!({"path":arg_str(args,"path")?,"bytes_written":content.len()}))
            }
            "edit_file" => {
                let p = resolve(cfg,args,"path",false)?;
                let old = arg_str(args,"old_text")?;
                let new = arg_str(args,"new_text")?;
                if old.is_empty() { return Err("old_text must not be empty".into()); }
                let current = read_text(&p,cfg.max_read_bytes)?;
                let count = current.matches(old).count();
                if count != 1 { return Err(format!("edit requires exactly one match; found {count}")); }
                let updated = current.replacen(old,new,1);
                if updated.len() as u64 > cfg.max_write_bytes { return Err("edited file exceeds write limit".into()); }
                atomic_write(&p,updated.as_bytes())?;
                Ok(json!({"path":arg_str(args,"path")?,"matches_replaced":1,"bytes_written":updated.len()}))
            }
            "delete_file" => {
                ensure_destructive(args)?;
                let p = resolve(cfg,args,"path",false)?;
                if !p.is_file() { return Err("delete_file only deletes regular files".into()); }
                if arg_bool(args,"dry_run",false) { return Ok(json!({"dry_run":true,"would_delete":arg_str(args,"path")?})); }
                fs::remove_file(&p).map_err(|e| format!("delete failed: {e}"))?;
                Ok(json!({"deleted":arg_str(args,"path")?}))
            }
            "create_directory" => {
                let p = resolve(cfg,args,"path",true)?;
                if arg_bool(args,"recursive",true) { fs::create_dir_all(&p) } else { fs::create_dir(&p) }
                    .map_err(|e| format!("directory creation failed: {e}"))?;
                Ok(json!({"created":arg_str(args,"path")?}))
            }
            "move_path" => {
                ensure_destructive(args)?;
                let src_args = args.clone();
                let src = resolve(cfg,&src_args,"source",false)?;
                let dst = resolve(cfg,args,"destination",true)?;
                if dst.exists() { return Err("destination already exists".into()); }
                if arg_bool(args,"dry_run",false) { return Ok(json!({"dry_run":true,"source":arg_str(args,"source")?,"destination":arg_str(args,"destination")?})); }
                fs::rename(src,&dst).map_err(|e| format!("move failed: {e}"))?;
                Ok(json!({"moved":true,"source":arg_str(args,"source")?,"destination":arg_str(args,"destination")?}))
            }
            "copy_file" => {
                let src = resolve(cfg,args,"source",false)?;
                let dst = resolve(cfg,args,"destination",true)?;
                if !src.is_file() { return Err("copy_file source must be a regular file".into()); }
                if dst.exists() { return Err("destination already exists".into()); }
                let m = fs::metadata(&src).map_err(|e| e.to_string())?;
                if m.len() > cfg.max_read_bytes { return Err("source exceeds copy size limit".into()); }
                fs::copy(src,&dst).map_err(|e| format!("copy failed: {e}"))?;
                Ok(json!({"copied":true,"destination":arg_str(args,"destination")?}))
            }
            "search_files" | "search_content" => {
                let base = resolve(cfg,args,"path",false)?;
                if !base.is_dir() { return Err("search path is not a directory".into()); }
                let query = arg_str(args,"query")?.to_lowercase();
                if query.is_empty() { return Err("query must not be empty".into()); }
                let limit = arg_usize(args,"max_results",cfg.max_search_results).min(cfg.max_search_results).max(1);
                let mut stack = vec![base.clone()];
                let mut found = Vec::new();
                while let Some(dir) = stack.pop() {
                    for entry in fs::read_dir(&dir).map_err(|e| e.to_string())? {
                        let entry = entry.map_err(|e| e.to_string())?;
                        let p = entry.path();
                        let ty = entry.file_type().map_err(|e| e.to_string())?;
                        if ty.is_symlink() { continue; }
                        if ty.is_dir() { stack.push(p.clone()); continue; }
                        if !ty.is_file() { continue; }
                        let rel_path = p.strip_prefix(root_for(cfg,args)?).unwrap_or(&p);
                        let rel = rel_path.components().map(|component| component.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
                        if name == "search_files" {
                            if entry.file_name().to_string_lossy().to_lowercase().contains(&query) { found.push(json!({"path":rel})); }
                        } else if let Ok(content) = read_text(&p,cfg.max_read_bytes) {
                            for (line_no,line) in content.lines().enumerate() {
                                if line.to_lowercase().contains(&query) {
                                    found.push(json!({"path":rel,"line":line_no+1,"text":line.chars().take(500).collect::<String>()}));
                                    if found.len() >= limit { break; }
                                }
                            }
                        }
                        if found.len() >= limit { break; }
                    }
                    if found.len() >= limit { break; }
                }
                Ok(json!({"results":found,"truncated":found.len()>=limit,"max_results":limit}))
            }
            "get_metadata" => {
                let p = resolve(cfg,args,"path",false)?;
                metadata_json(&p)
            }
            _ => return Err(format!("unknown tool: {name}")),
        }
    })();
    match result {
        Ok(value) => ok_text(value.to_string()),
        Err(message) => err(message),
    }
}

pub fn handle_message(cfg: &ServerConfig, message: Value) -> Option<Value> {
    let id = message.get("id").cloned();
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    let params = message.get("params").cloned().unwrap_or_else(|| json!({}));
    let response = match method {
        "initialize" => Some(json!({"protocolVersion":PROTOCOL_VERSION,"capabilities":{"tools":{}},"serverInfo":{"name":"mcpfs","version":env!("CARGO_PKG_VERSION")}})),
        "notifications/initialized" => None,
        "ping" => Some(json!({})),
        "tools/list" => Some(json!({"tools":tool_definitions()})),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            Some(call_tool(cfg,name,&args))
        }
        _ => {
            if id.is_none() { return None; }
            return Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":format!("method not found: {method}")}}));
        }
    };
    let id = id?;
    Some(json!({"jsonrpc":"2.0","id":id,"result":response.unwrap_or_else(|| json!({}))}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    fn setup() -> (tempfile::TempDir, ServerConfig) {
        let d = tempdir().unwrap();
        let cfg = ServerConfig::new(vec![d.path().to_path_buf()]).unwrap();
        (d,cfg)
    }
    fn text_result(v: Value) -> String {
        v["content"][0]["text"].as_str().unwrap().to_string()
    }
    #[test] fn config_requires_root() { assert!(ServerConfig::new(vec![]).is_err()); }
    #[test] fn list_is_sorted_and_hides_dotfiles() {
        let (_d,c)=setup();
        fs::write(c.roots[0].join("z.txt"),"z").unwrap();
        fs::write(c.roots[0].join("a.txt"),"a").unwrap();
        fs::write(c.roots[0].join(".hidden"),"h").unwrap();
        let v=call_tool(&c,"list_directory",&json!({"path":"."}));
        let s=text_result(v);
        let parsed: Value=serde_json::from_str(&s).unwrap();
        assert_eq!(parsed["entries"].as_array().unwrap().len(),2);
        assert_eq!(parsed["entries"][0]["name"],"a.txt");
    }
    #[test] fn read_and_write_roundtrip() {
        let (_d,c)=setup();
        call_tool(&c,"write_file",&json!({"path":"hello.txt","content":"hello"}));
        let v=call_tool(&c,"read_file",&json!({"path":"hello.txt"}));
        assert!(text_result(v).contains("\"content\":\"hello\""));
    }
    #[test] fn create_file_refuses_overwrite() {
        let (_d,c)=setup();
        fs::write(c.roots[0].join("x"),"old").unwrap();
        assert!(call_tool(&c,"create_file",&json!({"path":"x","content":"new"}))["isError"]==true);
        assert_eq!(fs::read_to_string(c.roots[0].join("x")).unwrap(),"old");
    }
    #[test] fn rejects_parent_traversal() {
        let (_d,c)=setup();
        assert!(call_tool(&c,"read_file",&json!({"path":"../outside"}))["isError"]==true);
    }
    #[test] fn requires_explicit_delete_authorization() {
        let (_d,c)=setup();
        fs::write(c.roots[0].join("x"),"x").unwrap();
        assert!(call_tool(&c,"delete_file",&json!({"path":"x"}))["isError"]==true);
        assert!(c.roots[0].join("x").exists());
    }
    #[test] fn dry_run_does_not_delete() {
        let (_d,c)=setup();
        fs::write(c.roots[0].join("x"),"x").unwrap();
        call_tool(&c,"delete_file",&json!({"path":"x","allow_destructive":true,"dry_run":true}));
        assert!(c.roots[0].join("x").exists());
    }
    #[test] fn edit_requires_unique_match() {
        let (_d,c)=setup();
        fs::write(c.roots[0].join("x"),"one one").unwrap();
        assert!(call_tool(&c,"edit_file",&json!({"path":"x","old_text":"one","new_text":"two"}))["isError"]==true);
    }
    #[test] fn content_search_reports_line_numbers() {
        let (_d,c)=setup();
        fs::write(c.roots[0].join("x.txt"),"alpha\nneedle here\nomega").unwrap();
        let v=call_tool(&c,"search_content",&json!({"path":".","query":"needle"}));
        assert!(text_result(v).contains("\"line\":2"));
    }
    #[test] fn metadata_reports_file_size() {
        let (_d,c)=setup();
        fs::write(c.roots[0].join("x"),"12345").unwrap();
        let v=call_tool(&c,"get_metadata",&json!({"path":"x"}));
        assert!(text_result(v).contains("\"size_bytes\":5"));
    }
    #[test] fn protocol_initialize_and_tools_list() {
        let (_d,c)=setup();
        let init=handle_message(&c,json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}})).unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"],"mcpfs");
        let list=handle_message(&c,json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).unwrap();
        assert!(list["result"]["tools"].as_array().unwrap().len() >= 10);
    }
}
