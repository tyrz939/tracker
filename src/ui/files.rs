//! Song identity, history and checked sketchbook writes. File ownership comes
//! from the sketch directory, never from the song's display category.
use super::*;
use crate::model::Song;
use std::{fs, io::Write, path::Path};

#[derive(Default)]
pub(super) struct Documents {
    originals: Vec<Song>,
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
                    docs.paths.insert(i, path);
                    docs.owned.insert(i);
                }
            }
        }
        docs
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
                fs::rename(&tmp, path)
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
pub(super) fn reserve_wav(dir: &Path, stem: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for number in 1.. {
        let name = if number == 1 {
            format!("{stem}.wav")
        } else {
            format!("{stem}-{number}.wav")
        };
        let path = dir.join(name);
        match fs::File::create_new(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    unreachable!()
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
        self.docs.name = if rename {
            player::title(&self.songs[self.selected].name)
        } else {
            String::new()
        };
        self.docs.error = None;
        self.picker.focus_name = true;
        self.interaction.pending = None;
        self.dialog = Some(if rename { Dialog::Rename } else { Dialog::New });
    }
    pub(super) fn name_song(&mut self, rename: bool) -> Result<(), String> {
        let slug = slug(&self.docs.name);
        if slug.is_empty() || slug.len() > 120 {
            return Err("Enter a short name with letters or numbers.".into());
        }
        let id = format!("custom-{slug}");
        if self
            .songs
            .iter()
            .enumerate()
            .any(|(i, s)| s.name == id && (!rename || i != self.selected))
        {
            return Err("That name is taken. Choose another.".into());
        }
        self.interaction.pending = None;
        self.interaction.highlight = None;
        if rename {
            let i = self.selected;
            if !self.docs.owns(i) {
                return Err("Save an editable copy first.".into());
            }
            self.lib.songs[i].name = id.clone();
            self.history.rename(&id);
            self.commit_song_edit(i);
        } else {
            let idx = self.append_song(editor::new_song_template(&id, &self.inst_names));
            self.select_song(idx);
            self.dirty_songs.insert(idx);
            self.tab = WorkspaceTab::Pattern;
            self.edit_mode = true;
            self.follow = false;
        }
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
    pub(super) fn save_song(&mut self, index: usize) -> Result<PathBuf, String> {
        let dir = self
            .sketch_dir
            .clone()
            .ok_or("Sketchbook unavailable. Reload the library before saving.")?;
        let mut song = self.lib.songs[index].clone();
        let copy = !self.docs.owns(index);
        let old_path = self.docs.paths.get(&index);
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
                    !self.songs.iter().any(|s| &s.name == id)
                        && !dir.join(format!("{id}.toml")).exists()
                })
                .unwrap();
        }
        let path = old_path
            .cloned()
            .unwrap_or_else(|| dir.join(format!("{}.toml", song.name)));
        if path.parent() != Some(dir.as_path()) {
            return Err("Invalid song filename.".into());
        }
        let text = editor::song_to_toml(&song);
        let parsed =
            engine::read_song(&text).map_err(|e| format!("Cannot save {}. {e}", song.name))?;
        // Validate against the actual on-disk library, without other unsaved edits.
        let mut disk =
            engine::library_live(&dir).map_err(|e| format!("Cannot read sketchbook. {e}"))?;
        if let Some(old) = old_path {
            let prev = engine::read_song(&fs::read_to_string(old).map_err(|e| e.to_string())?)?;
            if prev.name != self.docs.originals[index].name {
                return Err("The song changed on disk. Reload before saving.".into());
            }
            if let Some(i) = disk.songs.iter().position(|s| s.name == prev.name) {
                disk.songs.remove(i);
            }
        }
        disk.songs.push(parsed);
        if let Some(e) = crate::model::check(&disk).into_iter().next() {
            return Err(format!("Cannot save. {e}"));
        }
        write_checked(&path, &text, old_path.is_some())?;
        let target = if copy {
            let playing = self.view();
            let idx = self.append_song(song.clone());
            self.lib.songs[index] = self.docs.originals[index].clone();
            self.commit_song_edit(index);
            if index == self.selected {
                let mut history = std::mem::take(&mut self.history);
                history.rename(&song.name);
                self.select_song(idx);
                self.history = history;
                self.reveal = true;
                self.bank_filter = None;
                self.search.clear();
                if playing.snap.is_some_and(|s| s.song == index) {
                    self.play_selected();
                    if playing.paused {
                        self.with_engine(|e| e.set_paused(true));
                    }
                }
            } else if let Some(mut h) = self.docs.histories.remove(&index) {
                h.rename(&song.name);
                self.docs.histories.insert(idx, h);
            }
            idx
        } else {
            index
        };
        self.docs.originals[target] = song;
        self.docs.paths.insert(target, path.clone());
        self.dirty_songs.remove(&index);
        Ok(path)
    }
}
