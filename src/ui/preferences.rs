//! Optional per-user preferences. Silent previews never use or write them.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Preferences {
    song: String,
    workspace: String,
    volume: Option<f32>,
    size: Option<[f32; 2]>,
}
fn file() -> Option<PathBuf> {
    // Tests must never read or replace the real settings.
    if cfg!(test) {
        return None;
    }
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join("RT").join("player.json"))
}
impl Preferences {
    pub(super) fn read() -> Self {
        if std::env::var("RT_UI_PREVIEW")
            .ok()
            .is_some_and(|s| controls::preview_mode(&s).is_some())
        {
            return Self::default();
        }
        file()
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default()
    }
    pub(super) fn size(&self) -> [f32; 2] {
        self.size
            .filter(|[w, h]| (810. ..=8192.).contains(w) && (500. ..=8192.).contains(h))
            .unwrap_or([1560., 920.])
    }
    pub(super) fn restore(&self, a: &mut App) {
        if let Some(index) = a.songs.iter().position(|s| s.name == self.song) {
            a.select_song(index);
            a.reveal = true;
        }
        if let Some(v) = self.volume.filter(|v| (0. ..=1.).contains(v)) {
            a.with_engine(|e| e.set_master(v));
            if v == 0. {
                a.set_status("Volume is zero. Raise Volume to hear audio.", AMBER);
            }
        }
        a.tab = match self.workspace.as_str() {
            "Pattern" => WorkspaceTab::Pattern,
            "SynthLab" => WorkspaceTab::SynthLab,
            "Mixer" => WorkspaceTab::Mixer,
            _ => WorkspaceTab::Listen,
        };
    }
}
impl App {
    pub(super) fn remember(&self) {
        if self.interaction.preview {
            return;
        }
        let Some(path) = file() else {
            return;
        };
        let prefs = Preferences {
            song: self.songs[self.selected].name.clone(),
            workspace: format!("{:?}", self.tab),
            volume: Some(self.view().master),
            size: self.interaction.window_size,
        };
        if let Ok(data) = serde_json::to_vec(&prefs)
            && let Some(dir) = path.parent()
            && std::fs::create_dir_all(dir).is_ok()
        {
            let _ = std::fs::write(path, data);
        }
    }
}
