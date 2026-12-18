//! Directory entry durability for the snapshot store and its startup paths.

use std::fs;
use std::io;
use std::path::Path;

pub(crate) fn sync(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    fs::File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Persist each newly created directory's name in its parent. Logging may
/// create the data directory before the snapshot writer opens its lock.
pub(crate) fn create_all(path: &Path) -> io::Result<()> {
    if cfg!(unix) {
        create_with(path, sync)
    } else {
        fs::create_dir_all(path)
    }
}

fn create_with(
    path: &Path,
    mut sync_parent: impl FnMut(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let mut parents = Vec::new();
    for dir in path.ancestors() {
        if dir.as_os_str().is_empty() || dir.try_exists()? {
            break;
        }
        if let Some(parent) = dir.parent() {
            parents.push(if parent.as_os_str().is_empty() {
                Path::new(".")
            } else {
                parent
            });
        }
    }
    fs::create_dir_all(path)?;
    for parent in parents {
        sync_parent(parent)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io;

    #[test]
    fn new_directories_are_synced_up_to_the_first_existing_parent() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let root = base.join("new/data/sentences");
        let mut visited = Vec::new();
        super::create_with(&root, |dir| {
            assert!(root.is_dir());
            visited.push(dir.to_path_buf());
            super::sync(dir)
        })
        .unwrap();
        assert_eq!(
            visited,
            [base.join("new/data"), base.join("new"), base.to_owned()]
        );
        super::create_with(&root, |_| panic!("already exists")).unwrap();
        let error =
            super::create_with(
                &root.join("snapshots"),
                |_| Err(io::ErrorKind::Other.into()),
            )
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Other);
    }
}
