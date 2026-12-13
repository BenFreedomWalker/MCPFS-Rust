use mcpfs::{call_tool, ServerConfig};
use serde_json::{json, Value};
use std::fs;
use tempfile::tempdir;

fn setup() -> (tempfile::TempDir, ServerConfig) {
    let d=tempdir().unwrap();
    let c=ServerConfig::new(vec![d.path().to_path_buf()]).unwrap();
    (d,c)
}
fn payload(v: Value) -> Value {
    serde_json::from_str(v["content"][0]["text"].as_str().unwrap()).unwrap()
}
#[test]
fn directory_creation_and_nested_write() {
    let (_d,c)=setup();
    let a=call_tool(&c,"create_directory",&json!({"path":"a/b","recursive":true}));
    assert_ne!(a["isError"],true);
    let w=call_tool(&c,"write_file",&json!({"path":"a/b/data.txt","content":"data"}));
    assert_ne!(w["isError"],true);
    assert_eq!(fs::read_to_string(c.roots[0].join("a/b/data.txt")).unwrap(),"data");
}
#[test]
fn copy_and_move_behave_without_overwrite() {
    let (_d,c)=setup();
    fs::write(c.roots[0].join("source.txt"),"contents").unwrap();
    assert_ne!(call_tool(&c,"copy_file",&json!({"source":"source.txt","destination":"copy.txt"}))["isError"],true);
    assert_eq!(fs::read_to_string(c.roots[0].join("copy.txt")).unwrap(),"contents");
    assert_ne!(call_tool(&c,"move_path",&json!({"source":"copy.txt","destination":"moved.txt","allow_destructive":true}))["isError"],true);
    assert!(!c.roots[0].join("copy.txt").exists());
    assert!(c.roots[0].join("moved.txt").exists());
}
#[test]
fn file_search_finds_nested_name() {
    let (_d,c)=setup();
    fs::create_dir(c.roots[0].join("nested")).unwrap();
    fs::write(c.roots[0].join("nested/target.log"),"x").unwrap();
    let v=payload(call_tool(&c,"search_files",&json!({"path":".","query":"target"})));
    assert_eq!(v["results"][0]["path"],"nested/target.log");
}
#[cfg(unix)]
#[test]
fn symlink_escape_is_rejected() {
    use std::os::unix::fs::symlink;
    let (d,c)=setup();
    let outside=tempdir().unwrap();
    fs::write(outside.path().join("secret"),"secret").unwrap();
    symlink(outside.path(),d.path().join("escape")).unwrap();
    let v=call_tool(&c,"read_file",&json!({"path":"escape/secret"}));
    assert_eq!(v["isError"],true);
}
#[test]
fn search_result_limit_is_enforced() {
    let (_d,c)=setup();
    for i in 0..8 { fs::write(c.roots[0].join(format!("match-{i}.txt")),"x").unwrap(); }
    let v=payload(call_tool(&c,"search_files",&json!({"path":".","query":"match","max_results":3})));
    assert_eq!(v["results"].as_array().unwrap().len(),3);
    assert_eq!(v["truncated"],true);
}
