use std::collections::HashSet;
use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::model::{TaskId, Workspace};

#[derive(Clone, Debug)]
pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// Path to the workspace file. `OCTARA_PROJECTS_DIR` overrides its parent directory.
    pub fn default_path() -> Option<PathBuf> {
        if let Some(directory) = env_path("OCTARA_PROJECTS_DIR") {
            return Some(directory.join("workspace.json"));
        }

        let directory = if cfg!(target_vendor = "apple") {
            env_path("HOME")?.join("Library/Application Support/Octara Projects")
        } else if cfg!(windows) {
            env_path("LOCALAPPDATA").or_else(|| env_path("APPDATA"))?.join("Octara Projects")
        } else {
            env_path("XDG_DATA_HOME")
                .filter(|path| path.is_absolute())
                .or_else(|| env_path("HOME").map(|home| home.join(".local/share")))?
                .join("octara-projects")
        };
        Some(directory.join("workspace.json"))
    }

    /// A missing file starts a new workspace. Invalid data is returned to the caller.
    pub fn load(&self) -> io::Result<Workspace> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Workspace::default()),
            Err(error) => return Err(error),
        };
        let mut workspace: Workspace = serde_json::from_slice(&bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        workspace.next_id = next_task_id(&workspace).map_err(|message| io::Error::new(io::ErrorKind::InvalidData, message))?;
        Ok(workspace)
    }

    /// Publish a complete snapshot via atomic replacement in the same directory.
    pub fn save(&self, workspace: &Workspace) -> io::Result<()> {
        next_task_id(workspace).map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))?;
        let bytes = serde_json::to_vec(workspace).map_err(io::Error::from)?;
        let directory = self.path.parent().filter(|path| !path.as_os_str().is_empty()).unwrap_or(Path::new("."));
        fs::create_dir_all(directory)?;

        let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
        temporary.write_all(&bytes)?;
        temporary.as_file().sync_all()?;
        temporary.persist(&self.path).map_err(|error| error.error)?;
        Ok(())
    }
}

fn env_path(key: &str) -> Option<PathBuf> {
    env::var_os(key).filter(|value| !value.is_empty()).map(PathBuf::from)
}

fn next_task_id(workspace: &Workspace) -> Result<TaskId, &'static str> {
    let mut ids = HashSet::with_capacity(workspace.tasks.len());
    let mut highest_id: TaskId = 0;
    for task in &workspace.tasks {
        if task.id == 0 || !ids.insert(task.id) {
            return Err("Task IDs must be unique and greater than zero");
        }
        if !task.weight.is_finite() {
            return Err("Task weights must be finite");
        }
        highest_id = highest_id.max(task.id);
    }

    // Older snapshots may lack a counter. Keep a higher saved counter to avoid reusing deleted IDs.
    let next_id = highest_id.saturating_add(1).max(workspace.next_id);
    if next_id == TaskId::MAX {
        return Err("The workspace has exhausted its task IDs");
    }
    Ok(next_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Person, Priority, Project, SortOrder, Task};

    #[test]
    fn missing_file_loads_the_fixtures() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("workspace.json");
        let store = Store::new(path.clone());

        assert_eq!(store.load()?, Workspace::default());
        assert!(!path.exists());
        Ok(())
    }

    #[test]
    fn snapshot_round_trips_and_replaces_an_existing_file() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let store = Store::new(directory.path().join("profile").join("workspace.json"));
        let mut workspace = Workspace::default();
        store.save(&workspace)?;
        assert_eq!(store.load()?, workspace);

        workspace.preferences.sort = SortOrder::Title;
        workspace.tasks[0].comments.push("The overview is ready for review.".into());
        workspace.tasks[0].subtasks[1].done = true;
        workspace.tasks[0].subscribed = false;
        workspace.tasks[0].weight = 0.37;
        workspace.tasks.push(Task::new(workspace.next_id, "Plan the next cycle".into(), Project::Studio, Priority::Normal, Person::Sam));
        workspace.next_id += 2;
        store.save(&workspace)?;

        assert_eq!(store.load()?, workspace);
        assert_eq!(fs::read_dir(directory.path().join("profile"))?.count(), 1);
        Ok(())
    }

    #[test]
    fn older_snapshots_preserve_existing_tasks_and_default_added_fields() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("workspace.json");
        fs::write(
            &path,
            r#"{
                "tasks": [{ "id": 9, "title": "A saved task", "done": true, "project": "desktop",
                            "subtasks": [{ "title": "Review the design" }] }],
                "preferences": {},
                "legacy_field": true
            }"#,
        )?;
        let workspace = Store::new(path).load()?;
        let task = &workspace.tasks[0];

        assert_eq!(workspace.tasks.len(), 1);
        assert_eq!(workspace.next_id, 10);
        assert_eq!(workspace.preferences.sort, SortOrder::Recent);
        assert_eq!(task.title, "A saved task");
        assert_eq!(task.project, Project::Desktop);
        assert_eq!(task.priority, Priority::Normal);
        assert!(task.done && task.current_cycle);
        assert!(!task.subscribed && !task.subtasks[0].done);
        Ok(())
    }

    #[test]
    fn malformed_or_ambiguous_workspaces_return_invalid_data() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("workspace.json");
        let store = Store::new(path.clone());
        for content in [r#"{ "tasks": ["#, "{}", r#"{ "tasks": [{ "id": 2, "title": "First" }, { "id": 2, "title": "Duplicate" }] }"#] {
            fs::write(&path, content)?;
            assert_eq!(store.load().unwrap_err().kind(), io::ErrorKind::InvalidData);
            assert_eq!(fs::read_to_string(&path)?, content);
        }
        Ok(())
    }

    #[test]
    fn failed_save_preserves_the_last_valid_snapshot() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("workspace.json");
        let store = Store::new(path.clone());
        let mut workspace = Workspace::default();
        store.save(&workspace)?;
        let before = fs::read(&path)?;

        workspace.tasks[0].weight = f64::NAN;
        assert_eq!(store.save(&workspace).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert_eq!(fs::read(&path)?, before);
        assert_eq!(fs::read_dir(directory.path())?.count(), 1);
        Ok(())
    }

    #[test]
    fn failed_replacement_cleans_up_the_temporary_file() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("workspace.json");
        fs::create_dir(&path)?;

        assert!(Store::new(path.clone()).save(&Workspace::default()).is_err());
        assert!(path.is_dir());
        assert_eq!(fs::read_dir(directory.path())?.count(), 1);
        Ok(())
    }
}
