//! Where the running editor's MCP endpoint lives, shared with the stdio bridge through a small file.

use serde::{Deserialize, Serialize};
use std::{
    hash::{BuildHasher, RandomState},
    path::PathBuf,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionInfo {
    pub port: u16,
    pub token: String,
}

impl ConnectionInfo {
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/mcp", self.port)
    }

    /// A fresh random token (OS-seeded hashers; good enough for a localhost-only secret).
    pub fn new_token() -> String {
        let pid = std::process::id();
        format!("{:016x}{:016x}", RandomState::new().hash_one(pid), RandomState::new().hash_one(std::time::SystemTime::now()))
    }

    fn path() -> Option<PathBuf> {
        directories::ProjectDirs::from("app", "GreatPixel", "GreatPixel").map(|d| d.config_dir().join("mcp.json"))
    }

    pub fn save(&self) -> std::io::Result<()> {
        let p = Self::path().ok_or_else(|| std::io::Error::other("no config directory"))?;
        std::fs::create_dir_all(p.parent().expect("file has a parent"))?;
        std::fs::write(&p, serde_json::to_vec(self).expect("serializes"))?;
        restrict_permissions(&p);
        Ok(())
    }

    pub fn load() -> Option<Self> {
        serde_json::from_slice(&std::fs::read(Self::path()?).ok()?).ok()
    }

    pub fn remove() {
        if let Some(p) = Self::path() {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// The token file is a secret: owner-only on Unix.
fn restrict_permissions(_p: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(_p, std::fs::Permissions::from_mode(0o600));
    }
}
