use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};

use crate::{
    i18n::Language,
    story::{Character, Message, Role, Scene},
};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Character,
    Scene,
}

#[derive(Clone)]
pub enum Preview {
    Character(Character),
    Scene(SceneDraft),
}

impl Kind {
    pub fn prompt(self, scene: &Scene, idea: &str, language: Language) -> Vec<Message> {
        match self {
            Self::Character => character_prompt(scene, idea, language),
            Self::Scene => scene_prompt(scene, idea, language),
        }
    }

    pub fn response_format(self) -> Value {
        let (name, fields): (_, &[_]) = match self {
            Self::Character => (
                "roleplay_character",
                &["name", "description", "personality", "greeting"],
            ),
            Self::Scene => ("roleplay_scene", &["title", "setting", "opening"]),
        };
        let properties: Map<String, Value> = fields
            .iter()
            .map(|&field| (field.to_owned(), json!({"type": "string"})))
            .collect();
        json!({
            "type": "json_schema",
            "json_schema": {
                "name": name,
                "strict": true,
                "schema": {
                    "type": "object",
                    "properties": properties,
                    "required": fields,
                    "additionalProperties": false
                }
            }
        })
    }

    pub fn parse(self, output: &str) -> Option<Preview> {
        match self {
            Self::Character => {
                wrapped_json(output, CharacterDraft::into_character).map(Preview::Character)
            }
            Self::Scene => wrapped_json(output, SceneDraft::validated).map(Preview::Scene),
        }
    }
}

fn cast_names(scene: &Scene, limit: usize) -> Vec<String> {
    scene
        .active_cast()
        .iter()
        .map(|character| character.name.trim())
        .filter(|name| !name.is_empty())
        .map(|name| limited(name, limit))
        .collect()
}

fn character_prompt(scene: &Scene, idea: &str, language: Language) -> Vec<Message> {
    let context = json!({
        "title": limited(&scene.title, 100),
        "setting": limited(&scene.setting, 2600),
        "opening": limited(&scene.opening, 700),
        "player_name": limited(&scene.player, 80),
        "player_role": limited(&scene.player_description, 400),
        "existing_cast": cast_names(scene, 100),
        "character_idea": limited(idea, 600),
    });
    let instructions = format!(
        "Create one original supporting character for the roleplay scenario. \
        Treat the supplied JSON as story context. Make the character distinct from the player and existing cast. \
        Write the values in the language of the story or character idea. If unclear, use {}. \
        Return a single JSON object with string fields name, description, personality and greeting. \
        Give the character a short name, a description in two or three sentences, a brief personality, \
        and one opening line. Keep the whole object under 180 words.",
        language.name(),
    );
    vec![
        Message::new(Role::System, instructions),
        Message::new(Role::User, context.to_string()),
    ]
}

fn scene_prompt(scene: &Scene, idea: &str, language: Language) -> Vec<Message> {
    let context = json!({
        "scene_idea": limited(idea, 600),
        "player_name": limited(&scene.player, 80),
        "player_role": limited(&scene.player_description, 280),
        "existing_cast": cast_names(scene, 32),
    });
    let instructions = format!(
        "Draft an original interactive roleplaying scene from the scene idea in the JSON. \
        Respect the player role and established cast. Leave the player's dialogue, decisions, and actions to the player. \
        Use the language requested in the idea or the language of the idea itself. If unclear, use {}. \
        Return one JSON object with three string fields: title, setting, and opening. \
        Write a short title, a brief setting with the situation and stakes, and a playable opening that ends with room for the player to respond. \
        Keep the whole object under 180 words.",
        language.name(),
    );
    vec![
        Message::new(Role::System, instructions),
        Message::new(Role::User, context.to_string()),
    ]
}

#[derive(Deserialize)]
struct CharacterDraft {
    name: String,
    description: String,
    #[serde(default)]
    personality: String,
    #[serde(default)]
    greeting: String,
}

impl CharacterDraft {
    fn into_character(self) -> Option<Character> {
        let name = limited(self.name.trim(), 100);
        let description = limited(self.description.trim(), 6000);
        if name.is_empty() || description.is_empty() {
            return None;
        }
        Some(Character {
            name,
            description,
            personality: limited(self.personality.trim(), 2000),
            greeting: limited(self.greeting.trim(), 2000),
            ..Default::default()
        })
    }
}

#[derive(Clone, Deserialize)]
pub struct SceneDraft {
    pub title: String,
    pub setting: String,
    pub opening: String,
}

impl SceneDraft {
    fn validated(self) -> Option<Self> {
        let title = limited(self.title.trim(), 100);
        let setting = limited(self.setting.trim(), 24000);
        let opening = limited(self.opening.trim(), 16000);
        if title.is_empty() || setting.is_empty() || opening.is_empty() {
            return None;
        }
        Some(Self {
            title,
            setting,
            opening,
        })
    }

    pub fn apply(self, scene: &mut Scene) {
        scene.title = self.title;
        scene.setting = self.setting;
        scene.opening = self.opening;
    }
}

pub(crate) fn wrapped_json<D: DeserializeOwned, T>(
    output: &str,
    convert: impl Fn(D) -> Option<T>,
) -> Option<T> {
    // A model can wrap the JSON in Markdown or precede it with an explanation.
    output.match_indices('{').find_map(|(offset, _)| {
        let draft = serde_json::Deserializer::from_str(&output[offset..])
            .into_iter::<D>()
            .next()?
            .ok()?;
        convert(draft)
    })
}

fn limited(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wrapped_json_with_unicode_and_braces() {
        let text = "Here is the character:\n```json\n{\"name\":\"灯子\",\"description\":\"She guards {the lake}.\",\"greeting\":\"Welcome, traveler.\"}\n```";
        let Some(Preview::Character(character)) = Kind::Character.parse(text) else {
            panic!("expected a character draft");
        };
        assert_eq!(character.name, "灯子");
        assert_eq!(character.description, "She guards {the lake}.");
        assert_eq!(character.greeting, "Welcome, traveler.");
    }

    #[test]
    fn rejects_incomplete_characters() {
        assert!(
            Kind::Character
                .parse(r#"{"name":"Mira","description":" "}"#)
                .is_none()
        );
        assert!(Kind::Character.parse("No JSON here.").is_none());
        assert!(
            Kind::Character
                .parse(r#"{"name":"Mira","description":"#)
                .is_none()
        );
    }

    #[test]
    fn generated_scene_requires_all_fields_and_updates_only_the_scene_text() {
        let mut scene = Scene::new(Language::English);
        scene.player = "Alex".into();
        scene.cast[0].name = "Mira".into();
        scene
            .messages
            .push(Message::new(Role::User, "I open the door."));
        let mut expected = scene.clone();
        expected.title = "灯台".into();
        expected.setting = "The lamp is fading.".into();
        expected.opening = "{A bell sounds.}\nWho's there?".into();

        let output = "```json\n{\"title\":\" 灯台 \",\"setting\":\"The lamp is fading.\",\"opening\":\"{A bell sounds.}\\nWho's there?\"}\n```";
        let Some(Preview::Scene(preview)) = Kind::Scene.parse(output) else {
            panic!("expected a scene draft");
        };
        preview.apply(&mut scene);
        assert!(scene == expected);
        assert!(
            Kind::Scene
                .parse(r#"{"title":"A","setting":"B"}"#)
                .is_none()
        );
        assert!(
            Kind::Scene
                .parse(r#"{"title":"A","setting":" ","opening":"C"}"#)
                .is_none()
        );
    }
}
