use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::i18n::{Key as T, Language};

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Character {
    pub name: String,
    pub description: String,
    pub personality: String,
    pub scenario: String,
    pub greeting: String,
    pub examples: String,
    pub instructions: String,
    pub after_history: String,
    pub portrait: Option<Uuid>,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
    System,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: String,
}

impl Message {
    pub fn new(role: Role, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    pub id: Uuid,
    pub title: String,
    pub setting: String,
    pub opening: String,
    pub player: String,
    pub player_description: String,
    pub cast_size: usize,
    pub cast: Vec<Character>,
    pub messages: Vec<Message>,
}

impl Scene {
    pub fn new(language: Language) -> Self {
        Self {
            id: Uuid::new_v4(),
            title: language.text(T::NewStory).into(),
            setting: String::new(),
            opening: String::new(),
            player: language.text(T::You).into(),
            player_description: String::new(),
            cast_size: 1,
            cast: vec![Character::default()],
            messages: vec![],
        }
    }

    pub fn sample() -> Self {
        Self {
            title: "Where the Light Fades".into(),
            setting: "A house stands beside a forest lake, unmarked on any map. You're looking for a missing guide. The woman who lives there knows why no one lights the lanterns along the old trail anymore.".into(),
            opening: "At dusk, a warmly lit window comes into view between the trees. When you step onto the porch, the door opens before you can knock.\n\n“So you found the trail after all,” says a woman holding a lantern.".into(),
            player: "Traveler".into(),
            cast: vec![Character {
                name: "Mira".into(),
                description: "The woman who lives by the lake. Direct and observant, she recognizes people by their footsteps and rarely brings up the past first.".into(),
                ..Default::default()
            }],
            ..Self::new(Language::English)
        }
    }

    pub fn opening_text(&self) -> String {
        if !self.opening.trim().is_empty() {
            return self.opening.clone();
        }
        self.active_cast()
            .iter()
            .find(|c| !c.greeting.is_empty())
            .map(|c| self.substitute(&c.greeting, &c.name))
            .unwrap_or_default()
    }

    pub fn active_cast(&self) -> &[Character] {
        &self.cast[..self.cast_size.min(self.cast.len())]
    }

    pub fn remove_character(&mut self, index: usize) {
        let active = self.active_cast().len();
        if index < active {
            self.cast.remove(index);
            self.cast_size = active - 1;
        }
    }

    pub fn can_add_generated_character(&self) -> bool {
        self.cast_size < 12 || self.active_cast().contains(&Character::default())
    }

    pub fn add_generated_character(&mut self, character: Character) -> bool {
        if let Some(index) = self
            .active_cast()
            .iter()
            .position(|item| item == &Character::default())
        {
            self.cast[index] = character;
        } else if self.cast_size < 12 {
            self.cast
                .resize_with(self.cast.len().max(self.cast_size), Character::default);
            self.cast.insert(self.cast_size, character);
            self.cast_size += 1;
        } else {
            return false;
        }
        true
    }

    fn substitute(&self, text: &str, character: &str) -> String {
        text.replace("{{char}}", character)
            .replace("{{user}}", &self.player)
    }

    pub fn prompt(&self) -> Vec<Message> {
        let mut system = format!(
            "Narrate an interactive story in the language of the player's messages. \
            If their language is unclear, follow the scene's language. \
            Describe the setting and play the other characters. \
            Leave the player's speech, feelings, and actions up to the player. \
            In dialogue with multiple characters, identify each speaker. \
            Continue from the last turn and leave room for the player to respond.\n\n\
            Title: {}\nScenario: {}\nPlayer: {}. {}\nNumber of characters besides the player: {}.",
            self.title, self.setting, self.player, self.player_description, self.cast_size
        );
        let mut reminders = vec![];
        for (index, c) in self.active_cast().iter().enumerate() {
            let name = if c.name.trim().is_empty() {
                format!("Character {}", index + 1)
            } else {
                c.name.clone()
            };
            system.push_str(&format!("\n\n{name}"));
            for (label, value) in [
                ("Description", &c.description),
                ("Personality", &c.personality),
                ("Situation", &c.scenario),
                ("Dialogue examples", &c.examples),
                ("Card instructions", &c.instructions),
            ] {
                if !value.is_empty() {
                    system.push_str(&format!("\n{label}: {}", self.substitute(value, &name)));
                }
            }
            if !c.after_history.is_empty() {
                reminders.push(self.substitute(&c.after_history, &name));
            }
        }
        let opening = self.opening_text();
        if !opening.is_empty() {
            system.push_str(&format!("\n\nScene opening:\n{opening}"));
        }
        let mut messages = vec![Message::new(Role::System, system)];
        for message in &self.messages {
            if let Some(previous) = messages.last_mut().filter(|item| item.role == message.role) {
                previous.content.push_str("\n\n");
                previous.content.push_str(&message.content);
            } else {
                messages.push(message.clone());
            }
        }
        if let Some(last) = messages
            .last_mut()
            .filter(|m| m.role == Role::User && !reminders.is_empty())
        {
            last.content
                .push_str("\n\nInstructions for the next turn:\n");
            last.content.push_str(&reminders.join("\n"));
        }
        messages
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub id: Uuid,
    pub name: String,
    pub path: PathBuf,
    pub repo: Option<String>,
    #[serde(default)]
    pub format: ModelFormat,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum ModelFormat {
    #[default]
    Gguf,
    Mlx,
}

impl ModelFormat {
    pub const fn mlx_available() -> bool {
        cfg!(all(target_os = "macos", target_arch = "aarch64"))
    }
}

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub enum Backend {
    #[default]
    Cpu,
    Auto,
    Cuda,
    Vulkan,
    Metal,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub backend: Backend,
    pub layers: u32,
    pub context: u32,
    pub answer_tokens: u32,
    pub temperature: f32,
}

impl Settings {
    pub const CONTEXT_OPTIONS: [u32; 11] = [
        2048, 4096, 8192, 12288, 16384, 20480, 24576, 32768, 65536, 98304, 131072,
    ];
}

impl Default for Settings {
    fn default() -> Self {
        let backend = if cfg!(windows) {
            Backend::Auto
        } else if ModelFormat::mlx_available() {
            Backend::Metal
        } else {
            Backend::Cpu
        };
        Self {
            backend,
            layers: 99,
            context: 4096,
            answer_tokens: 400,
            temperature: 0.85,
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Library {
    #[serde(default)]
    pub language: Language,
    #[serde(default)]
    pub appearance: Appearance,
    #[serde(default = "existing_profile_setup")]
    pub setup_complete: bool,
    pub scenes: Vec<Scene>,
    pub current_scene: Uuid,
    pub models: Vec<Model>,
    pub selected_model: Option<Uuid>,
    pub engine_path: Option<PathBuf>,
    #[serde(default)]
    pub settings: Settings,
}

fn existing_profile_setup() -> bool {
    true
}

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub theme: Theme,
    pub high_contrast: bool,
    pub motion: Motion,
}

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Motion {
    #[default]
    On,
    System,
    Off,
}

impl Motion {
    pub const ALL: [Self; 3] = [Self::On, Self::System, Self::Off];

    pub fn id(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::System => "system",
            Self::Off => "off",
        }
    }

    pub fn label(self) -> T {
        match self {
            Self::On => T::MotionOn,
            Self::System => T::MotionSystem,
            Self::Off => T::MotionOff,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Forest,
    Black,
    Violet,
    White,
    Beige,
}

impl Theme {
    pub const ALL: [Self; 5] = [
        Self::Forest,
        Self::Black,
        Self::Violet,
        Self::White,
        Self::Beige,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Forest => "forest",
            Self::Black => "black",
            Self::Violet => "violet",
            Self::White => "white",
            Self::Beige => "beige",
        }
    }

    pub fn label(self) -> T {
        match self {
            Self::Forest => T::ThemeForest,
            Self::Black => T::ThemeBlack,
            Self::Violet => T::ThemeViolet,
            Self::White => T::ThemeWhite,
            Self::Beige => T::ThemeBeige,
        }
    }
}

impl Default for Library {
    fn default() -> Self {
        let scene = Scene {
            title: String::new(),
            player: String::new(),
            ..Scene::new(Language::default())
        };
        Self {
            language: Language::default(),
            appearance: Appearance::default(),
            setup_complete: false,
            current_scene: scene.id,
            scenes: vec![scene],
            models: vec![],
            selected_model: None,
            engine_path: None,
            settings: Settings::default(),
        }
    }
}

impl Library {
    pub fn scene(&self) -> &Scene {
        self.scenes
            .iter()
            .find(|scene| scene.id == self.current_scene)
            .expect("existing scene")
    }

    pub fn scene_mut(&mut self) -> &mut Scene {
        let id = self.current_scene;
        self.scenes
            .iter_mut()
            .find(|scene| scene.id == id)
            .expect("existing scene")
    }

    pub fn model(&self) -> Option<&Model> {
        self.models
            .iter()
            .find(|model| Some(model.id) == self.selected_model)
    }

    pub fn add_model(&mut self, model: Model) {
        if let Some(known) = self.models.iter().find(|known| known.path == model.path) {
            self.selected_model = Some(known.id);
        } else {
            self.selected_model = Some(model.id);
            self.models.push(model);
        }
    }

    #[cfg(all(windows, feature = "portable"))]
    fn asset_paths(&mut self) -> impl Iterator<Item = &mut PathBuf> {
        self.models
            .iter_mut()
            .map(|model| &mut model.path)
            .chain(&mut self.engine_path)
    }

    pub fn load(root: &Path) -> Result<Self> {
        let path = root.join("library.json");
        match fs::read(&path) {
            Ok(data) => {
                let mut library: Self = serde_json::from_slice(&data)
                    .with_context(|| T::ReadLibrary.with([path.display()]))?;
                #[cfg(all(windows, feature = "portable"))]
                for path in library.asset_paths() {
                    if path.is_relative() {
                        let base = crate::portable::asset_base(root);
                        *path = base.join(&*path);
                    }
                }
                if library.scenes.is_empty() {
                    library.scenes.push(Scene::new(library.language));
                }
                if !library
                    .scenes
                    .iter()
                    .any(|scene| scene.id == library.current_scene)
                {
                    library.current_scene = library.scenes[0].id;
                }
                Ok(library)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        fs::create_dir_all(root)?;
        let mut file = tempfile::NamedTempFile::new_in(root)?;
        #[cfg(all(windows, feature = "portable"))]
        let stored = {
            let mut library = self.clone();
            let base = crate::portable::asset_base(root);
            for path in library.asset_paths() {
                if let Ok(relative) = path.strip_prefix(base) {
                    *path = relative.to_owned();
                }
            }
            library
        };
        #[cfg(not(all(windows, feature = "portable")))]
        let stored = self;
        serde_json::to_writer_pretty(&mut file, &stored)?;
        file.flush()?;
        file.as_file().sync_all()?;
        file.persist(root.join("library.json"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_a_library_without_language_keeps_its_story_content() {
        let root = tempfile::tempdir().unwrap();
        let mut original = Library::default();
        original.scene_mut().title = "Старая история".into();
        original
            .scene_mut()
            .messages
            .push(Message::new(Role::User, "Открываю дверь."));
        let mut legacy = serde_json::to_value(&original).unwrap();
        legacy.as_object_mut().unwrap().remove("language");
        fs::write(root.path().join("library.json"), legacy.to_string()).unwrap();

        let mut loaded = Library::load(root.path()).unwrap();
        assert_eq!(loaded.language, Language::English);
        assert!(loaded.scenes == original.scenes);

        loaded.language = Language::Japanese;
        loaded.save(root.path()).unwrap();
        let reopened = Library::load(root.path()).unwrap();
        assert_eq!(reopened.language, Language::Japanese);
        assert!(reopened.scenes == original.scenes);
    }

    #[test]
    fn setup_and_appearance_are_backward_compatible() {
        let mut profile = Library::default();
        assert!(!profile.setup_complete);
        let mut old = serde_json::to_value(&profile).unwrap();
        old.as_object_mut().unwrap().remove("setup_complete");
        old.as_object_mut().unwrap().remove("appearance");
        let old: Library = serde_json::from_value(old).unwrap();
        assert!(old.setup_complete);
        assert!(old.appearance == Appearance::default());

        profile.setup_complete = true;
        profile.appearance = Appearance {
            theme: Theme::Violet,
            high_contrast: true,
            motion: Motion::System,
        };
        let restored: Library =
            serde_json::from_value(serde_json::to_value(&profile).unwrap()).unwrap();
        assert!(restored.setup_complete);
        assert!(restored.appearance == profile.appearance);

        let mut older = serde_json::to_value(&profile).unwrap();
        older["appearance"]
            .as_object_mut()
            .unwrap()
            .remove("motion");
        let upgraded: Library = serde_json::from_value(older).unwrap();
        assert!(upgraded.appearance.motion == Motion::On);
    }

    #[test]
    fn generated_characters_use_an_empty_slot_and_preserve_existing_cast() {
        let mut scene = Scene::new(Language::English);
        let first = Character {
            name: "Mira".into(),
            ..Default::default()
        };
        let second = Character {
            name: "Nika".into(),
            ..Default::default()
        };
        assert!(scene.add_generated_character(first.clone()));
        assert_eq!(scene.cast_size, 1);
        assert!(scene.add_generated_character(second.clone()));
        assert_eq!(scene.cast_size, 2);
        assert!(scene.active_cast() == [first.clone(), second.clone()]);
        scene.cast_size = 1;
        assert!(scene.add_generated_character(Character {
            name: "Ilya".into(),
            ..Default::default()
        }));
        assert!(scene.cast[0] == first && scene.cast[2] == second);
    }

    #[test]
    fn removes_only_the_selected_active_character_and_keeps_inactive_slots() {
        let mut scene = Scene::new(Language::English);
        scene.cast = ["Mira", "Nika", "Ilya", "Lea"]
            .map(|name| Character {
                name: name.into(),
                ..Default::default()
            })
            .into();
        scene.cast_size = 3;
        scene.remove_character(3);
        scene.remove_character(1);
        assert_eq!(scene.cast_size, 2);
        assert_eq!(
            scene
                .active_cast()
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            ["Mira", "Ilya"]
        );
        assert_eq!(scene.cast[2].name, "Lea");
        scene.remove_character(1);
        scene.remove_character(0);
        assert!(scene.active_cast().is_empty());
        assert_eq!(scene.cast_size, 0);
        assert_eq!(scene.cast[0].name, "Lea");
    }

    #[cfg(all(windows, feature = "portable"))]
    #[test]
    fn portable_library_restores_asset_paths_after_its_folder_moves() {
        for folder in ["EasyNovel-data", "EasyNovell-data"] {
            verify_portable_asset_paths(folder);
        }
    }

    #[cfg(all(windows, feature = "portable"))]
    fn verify_portable_asset_paths(folder: &str) {
        let temp = tempfile::tempdir().unwrap();
        let before = temp.path().join("first copy");
        let data = before.join(folder);
        let external = temp.path().join("external.gguf");
        let mut library = Library::default();
        library.add_model(Model {
            id: Uuid::new_v4(),
            name: "bundled".into(),
            repo: None,
            format: ModelFormat::Gguf,
            path: data.join("models").join("local.gguf"),
        });
        library.add_model(Model {
            id: Uuid::new_v4(),
            name: "external".into(),
            repo: None,
            format: ModelFormat::Gguf,
            path: external.clone(),
        });
        library.engine_path = Some(before.join("koboldcpp.exe"));
        library.save(&data).unwrap();
        let stored: Library =
            serde_json::from_slice(&fs::read(data.join("library.json")).unwrap()).unwrap();
        assert!(stored.models[0].path.is_relative());
        assert!(stored.engine_path.unwrap().is_relative());
        assert_eq!(stored.models[1].path, external);

        let after = temp.path().join("second copy");
        fs::rename(&before, &after).unwrap();
        let moved_data = after.join(folder);
        let reopened = Library::load(&moved_data).unwrap();
        assert_eq!(
            reopened.models[0].path,
            moved_data.join("models").join("local.gguf")
        );
        assert_eq!(reopened.models[1].path, external);
        assert_eq!(&reopened.engine_path.unwrap(), &after.join("koboldcpp.exe"));
    }
}
