use super::*;

fn tmp(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("auris-fs-{tag}-{}-{nanos}", std::process::id()))
}

#[test]
fn list_dirs_lists_only_directories_sorted() {
    let root = tmp("list");
    std::fs::create_dir_all(root.join("Rock")).unwrap();
    std::fs::create_dir_all(root.join("jazz")).unwrap();
    std::fs::create_dir_all(root.join("Pop")).unwrap();
    std::fs::write(root.join("note.txt"), "x").unwrap();
    let out = list_dirs(&root).unwrap();
    let names: Vec<&str> = out.dirs.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["jazz", "Pop", "Rock"]); // case-insensitive sort
    assert!(!out.truncated);
    assert_eq!(out.path, root.canonicalize().unwrap().to_string_lossy());
    assert!(out.parent.is_some());
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn list_dirs_rejects_file_and_missing_path() {
    let root = tmp("err");
    std::fs::create_dir_all(&root).unwrap();
    let f = root.join("a.txt");
    std::fs::write(&f, "x").unwrap();
    assert!(list_dirs(&f).is_err()); // a file is not a directory
    assert!(list_dirs(&root.join("nope")).is_err());
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn list_dirs_truncates_at_max() {
    let root = tmp("cap");
    std::fs::create_dir_all(&root).unwrap();
    for i in 0..MAX_DIRS + 10 {
        std::fs::create_dir_all(root.join(format!("d{i:04}"))).unwrap();
    }
    let out = list_dirs(&root).unwrap();
    assert_eq!(out.dirs.len(), MAX_DIRS);
    assert!(out.truncated);
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn roots_are_not_empty() {
    let r = roots();
    assert!(!r.is_empty());
    assert!(r.iter().all(|p| p.is_dir()));
    #[cfg(not(windows))]
    assert_eq!(r[0], PathBuf::from("/"));
}
