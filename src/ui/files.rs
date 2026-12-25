//! Song identity, history and checked sketchbook writes. File ownership comes
//! from the sketch directory, never from the song's display category.
use super::*;
use crate::model::Song;
use std::{fs, io::Write, path::Path};

#[derive(Default)]
pub(super) struct Documents {
    originals: Vec<Song>,
    loaded: BTreeMap<usize, String>,
    pub conflict: Option<usize>,
    pub rename_target: Option<usize>,
    pub saved_index: usize,
    paths: BTreeMap<usize, PathBuf>,
    owned: HashSet<usize>,
    pub histories: BTreeMap<usize, History>,
    pub name: String,
    pub error: Option<String>,
    pub export_title: String,
    pub mixer_before: Option<Song>,
    pub generation: u64,
}
impl Documents {
    pub fn load(lib: &Library, dir: Option<&Path>) -> Self {
        let mut docs = Self {
            originals: lib.songs.clone(),
            ..Default::default()
        };
        if let Some(dir) = dir
            && let Ok(files) = fs::read_dir(dir)
        {
            for f in files.flatten() {
                let path = f.path();
                if path.extension().is_none_or(|x| x != "toml")
                    || f.file_name() == "instruments.toml"
                {
                    continue;
                }
                if let Ok(text) = fs::read_to_string(&path)
                    && let Ok(s) = engine::read_song(&text)
                    && let Some(i) = lib.songs.iter().position(|x| x.name == s.name)
                {
                    docs.loaded.insert(i, text);
                    docs.paths.insert(i, path);
                    docs.owned.insert(i);
                }
            }
        }
        docs
    }
    /// True while the song still has its own file on disk.
    pub fn on_disk(&self, i: usize) -> bool {
        self.paths.get(&i).is_some_and(|p| p.exists())
    }
    pub fn owns(&self, i: usize) -> bool {
        self.owned.contains(&i)
    }
}
pub(super) fn slug(name: &str) -> String {
    name.split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_lowercase()
}

/// Windows briefly refuses to replace a file while a virus scanner or indexer
/// reads it, typically right after the previous save. Wait it out.
fn replace_file(tmp: &Path, path: &Path) -> std::io::Result<()> {
    let mut tries = 0;
    loop {
        match fs::rename(tmp, path) {
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && tries < 15 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(20));
            }
            done => return done,
        }
    }
}
fn write_checked(path: &Path, content: &str, replace: bool) -> Result<(), String> {
    let write = || -> std::io::Result<()> {
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&tmp)?;
        let result = file
            .write_all(content.as_bytes())
            .and_then(|_| file.sync_all());
        drop(file);
        let result = result.and_then(|_| {
            if replace {
                replace_file(&tmp, path)
            } else {
                fs::hard_link(&tmp, path)
            }
        });
        if !replace || result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    };
    write().map_err(|e| format!("Cannot save {}. {e}", path.display()))
}
/// Only publish the WAV name once all bytes have been written. A close during
/// rendering cannot leave an empty recording in the list of finished exports.
pub(super) fn publish_wav<T>(
    dir: &Path,
    stem: &str,
    write: impl FnOnce(&Path) -> Result<T, String>,
) -> Result<(PathBuf, T), String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!(".{stem}-{}.part", std::process::id()));
    fs::File::create_new(&tmp).map_err(|e| e.to_string())?;
    let result = write(&tmp).and_then(|value| {
        for number in 1.. {
            let name = if number == 1 {
                format!("{stem}.wav")
            } else {
                format!("{stem}-{number}.wav")
            };
            let path = dir.join(name);
            match fs::hard_link(&tmp, &path) {
                Ok(()) => return Ok((path, value)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.to_string()),
            }
        }
        unreachable!()
    });
    let _ = fs::remove_file(tmp);
    result
}
impl App {
    fn append_song(&mut self, song: Song) -> usize {
        let idx = self.songs.len();
        let by_name: BTreeMap<_, _> = self
            .inst_names
            .iter()
            .enumerate()
            .map(|(i, n)| (n.as_str(), i))
            .collect();
        let data = SongData::new(&song, &|n| by_name.get(n).copied().unwrap_or(0));
        self.docs.originals.push(song.clone());
        self.lib.songs.push(song);
        self.songs.push(data.clone());
        self.with_engine(|e| {
            e.add_song(data);
        });
        self.docs.owned.insert(idx);
        idx
    }
    pub(super) fn request_name(&mut self, rename: bool) {
        let target = self.export_target();
        self.docs.rename_target = rename.then_some(target);
        self.docs.name = if rename {
            player::title(&self.songs[target].name)
        } else {
            String::new()
        };
        self.docs.error = None;
        self.picker.focus_name = true;
        self.interaction.pending = None;
        self.dialog = Some(if rename { Dialog::Rename } else { Dialog::New });
    }
    pub(super) fn name_song(&mut self, rename: bool) -> Result<(), String> {
        let target = self.docs.rename_target.unwrap_or(self.selected);
        let slug = slug(&self.docs.name);
        if slug.is_empty() || slug.len() > 120 {
            return Err("Enter a short name with letters or numbers.".into());
        }
        let id = format!("custom-{slug}");
        if self
            .songs
            .iter()
            .enumerate()
            .any(|(i, s)| s.name == id && (!rename || i != target))
        {
            return Err("That name is taken. Choose another.".into());
        }
        self.interaction.pending = None;
        self.interaction.highlight = None;
        if rename {
            let i = target;
            if !self.docs.owns(i) {
                return Err("Save an editable copy first.".into());
            }
            self.lib.songs[i].name = id.clone();
            if i == self.selected {
                self.history.rename(&id);
            } else if let Some(h) = self.docs.histories.get_mut(&i) {
                h.rename(&id);
            }
            self.interaction.highlight = Some(i);
            self.commit_song_edit(i);
        } else {
            let idx = self.append_song(editor::new_song_template(&id, &self.inst_names));
            self.select_song(idx);
            self.dirty_songs.insert(idx);
            self.tab = WorkspaceTab::Pattern;
            self.edit_mode = true;
            self.follow = false;
        }
        self.collapsed_banks.remove(&SongBank::Custom);
        self.search.clear();
        self.bank_filter = None;
        self.reveal = true;
        self.set_status(
            format!(
                "{} {}. Save with Ctrl+S.",
                if rename { "Renamed to" } else { "Created" },
                player::title(&id)
            ),
            AMBER,
        );
        Ok(())
    }
    /// Whether an edit leaves the song with more problems than it had, so that
    /// a song that is already out of range can still be repaired step by step.
    pub(super) fn validate_change(&self, before: &Song, after: &Song) -> Result<(), String> {
        let Err(err) = self.validate_song(after) else {
            return Ok(());
        };
        if self.song_errors(after).len() > self.song_errors(before).len() {
            return Err(err);
        }
        Ok(())
    }
    fn song_errors(&self, song: &Song) -> Vec<String> {
        let lib = Library {
            songs: vec![song.clone()],
            instruments: self.lib.instruments.clone(),
        };
        let mut errs = crate::model::check(&lib);
        errs.retain(|msg| msg.starts_with("song "));
        errs
    }
    pub(super) fn validate_song(&self, song: &Song) -> Result<(), String> {
        match self.song_errors(song).into_iter().next() {
            Some(err) if err.contains(" MIDI ") && err.contains("outside") => Err(format!(
                "Some notes are outside this instrument’s range. {err}"
            )),
            Some(err) if err.contains("unsupported @") => Err(format!(
                "This instrument cannot play the selected articulation. {err}"
            )),
            Some(err) => Err(err),
            None => Ok(()),
        }
    }
    pub(super) fn save_song(&mut self, index: usize) -> Result<PathBuf, String> {
        self.write_song(index, false)
    }
    pub(super) fn write_song(&mut self, index: usize, force_copy: bool) -> Result<PathBuf, String> {
        let dir = self
            .sketch_dir
            .clone()
            .ok_or("Sketchbook unavailable. Reload the library before saving.")?;
        let mut song = self.lib.songs[index].clone();
        let copy = force_copy || !self.docs.owns(index);
        let old_path = self.docs.paths.get(&index).filter(|_| !copy);
        let mut names = HashSet::new();
        for entry in fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten() {
            let file = entry.path();
            if Some(&file) != old_path
                && file.extension().is_some_and(|x| x == "toml")
                && entry.file_name() != "instruments.toml"
                && let Ok(data) = fs::read_to_string(file)
                && let Ok(other) = engine::read_song(&data)
            {
                names.insert(other.name);
            }
        }

        if copy {
            let base = format!("{}-edit", song.name);
            song.name = (1..)
                .map(|n| {
                    if n == 1 {
                        base.clone()
                    } else {
                        format!("{base}-{n}")
                    }
                })
                .find(|id| {
                    !names.contains(id)
                        && !self.songs.iter().any(|s| &s.name == id)
                        && !dir.join(format!("{id}.toml")).exists()
                })
                .unwrap();
        }
        let path = old_path.cloned().unwrap_or_else(|| {
            (1..)
                .map(|n| {
                    dir.join(if n == 1 {
                        format!("{}.toml", song.name)
                    } else {
                        format!("{}-{n}.toml", song.name)
                    })
                })
                .find(|p| !p.exists())
                .unwrap()
        });
        if path.parent() != Some(dir.as_path()) {
            return Err("Invalid song filename.".into());
        }
        let text = editor::song_to_toml(&song);
        let parsed =
            engine::read_song(&text).map_err(|e| format!("Cannot save {}. {e}", song.name))?;
        self.validate_song(&parsed)
            .map_err(|err| format!("Cannot save. {err}"))?;
        if names.contains(&song.name)
            || self
                .songs
                .iter()
                .enumerate()
                .any(|(i, s)| i != index && s.name == song.name)
        {
            return Err("That song name is already in use.".into());
        }
        let replace = if let Some(old) = old_path {
            match fs::read_to_string(old) {
                Ok(data) if self.docs.loaded.get(&index) == Some(&data) => true,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                _ => {
                    self.docs.conflict.get_or_insert(index);
                    return Err(
                        "File changed outside RT. Save a copy to keep both versions.".into(),
                    );
                }
            }
        } else {
            false
        };
        write_checked(&path, &text, replace)?;
        if self.docs.conflict == Some(index) {
            self.docs.conflict = None;
        }

        let target = if copy {
            let playing = self.view();
            let idx = self.append_song(song.clone());
            self.collapsed_banks.remove(&SongBank::Custom);
            if let Some(s) = playing.snap.as_ref().filter(|s| s.song == index) {
                let set = self.interaction.switches.entry(idx).or_default();
                for (solo, flags) in [(false, &s.muted), (true, &s.solo)] {
                    for (t, &on) in flags.iter().enumerate() {
                        if on {
                            set.insert((t, solo));
                        }
                    }
                }
            } else if let Some(pending) = self.interaction.switches.get(&index).cloned() {
                self.interaction.switches.insert(idx, pending);
            }
            self.lib.songs[index] = self.docs.originals[index].clone();
            self.commit_song_edit(index);
            if index == self.selected {
                let mut history = std::mem::take(&mut self.history);
                history.rename(&song.name);
                // The copy has the same sections, so stay at the same cell.
                let place = (self.browse, self.follow, self.interaction.order_pos);
                let cursor = (self.cursor_row, self.cursor_track, self.track_filter);
                self.select_song(idx);
                (self.browse, self.follow, self.interaction.order_pos) = place;
                (self.cursor_row, self.cursor_track, self.track_filter) = cursor;
                self.history = history;
                self.reveal = true;
                self.bank_filter = None;
                self.search.clear();
                if playing.snap.is_some_and(|s| s.song == index) && self.tab == WorkspaceTab::Listen
                {
                    self.interaction.highlight = Some(idx);
                }
            } else if let Some(mut h) = self.docs.histories.remove(&index) {
                h.rename(&song.name);
                self.docs.histories.insert(idx, h);
            }
            if self.interaction.highlight == Some(index) {
                self.interaction.highlight = Some(idx);
            }
            idx
        } else {
            index
        };
        self.docs.saved_index = target;
        self.docs.loaded.insert(target, text);
        self.docs.originals[target] = song;
        self.docs.paths.insert(target, path.clone());
        self.dirty_songs.remove(&index);
        Ok(path)
    }
}
