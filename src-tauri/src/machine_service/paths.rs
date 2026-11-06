use std::path::PathBuf;

/// Where machine-wide state lives: `%ProgramData%\<identifier>`.
pub struct ServicePaths {
    root: PathBuf,
}

impl ServicePaths {
    pub const fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn for_identifier(identifier: &str) -> Result<Self, String> {
        let base = std::env::var_os("ProgramData")
            .filter(|value| !value.is_empty())
            .ok_or("ProgramData is not set for this process.")?;
        Ok(Self::new(PathBuf::from(base).join(identifier)))
    }

    pub fn root(&self) -> &std::path::Path {
        &self.root
    }

    pub fn config(&self) -> PathBuf {
        self.root.join("config.json")
    }

    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub fn lock(&self) -> PathBuf {
        self.root.join("private").join("owner.lock")
    }
}

/// The desktop app's own configuration for the account running this process
/// (Tauri's `app_config_dir` on Windows).
pub fn user_config(identifier: &str) -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA").filter(|value| !value.is_empty())?;
    Some(PathBuf::from(base).join(identifier).join("config.json"))
}
