use std::{collections::HashMap, fmt, sync::LazyLock};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum Language {
    #[serde(rename = "en")]
    #[default]
    English,
    #[serde(rename = "uk")]
    Ukrainian,
    #[serde(rename = "pl")]
    Polish,
    #[serde(rename = "ja")]
    Japanese,
    #[serde(rename = "es")]
    Spanish,
    #[serde(rename = "pt-BR")]
    Portuguese,
    #[serde(rename = "zh-Hans")]
    Chinese,
    #[serde(rename = "ru")]
    Russian,
}

impl Language {
    pub const ALL: [Self; 8] = [
        Self::English,
        Self::Ukrainian,
        Self::Polish,
        Self::Japanese,
        Self::Spanish,
        Self::Portuguese,
        Self::Chinese,
        Self::Russian,
    ];

    const SOURCES: [(&str, &str, &str); 8] = [
        ("en", "English", include_str!("../locales/en.json")),
        ("uk", "Українська", include_str!("../locales/uk.json")),
        ("pl", "Polski", include_str!("../locales/pl.json")),
        ("ja", "日本語", include_str!("../locales/ja.json")),
        ("es", "Español", include_str!("../locales/es.json")),
        (
            "pt-BR",
            "Português (Brasil)",
            include_str!("../locales/pt-BR.json"),
        ),
        (
            "zh-Hans",
            "简体中文",
            include_str!("../locales/zh-Hans.json"),
        ),
        ("ru", "Русский", include_str!("../locales/ru.json")),
    ];

    pub fn tag(self) -> &'static str {
        Self::SOURCES[self as usize].0
    }

    pub fn name(self) -> &'static str {
        Self::SOURCES[self as usize].1
    }

    pub fn from_tag(tag: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|language| language.tag() == tag)
    }

    pub fn text(self, key: Key) -> &'static str {
        CATALOGS[self as usize][&key]
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq)]
pub enum Key {
    Translate,
    TranslationLanguage,
    TranslationHint,
    TranslateDialogue,
    TranslatingScenario,
    TranslationProgress,
    TranslationPreview,
    ApplyTranslation,
    TranslationApplied,
    TranslationEmpty,
    TranslationInvalid,
    TranslationStale,
    DeviceAuto,
    AutoCuda,
    AutoCpu,
    CudaUnavailable,
    FitCuda,
    ModelPresets,
    PresetRecommended,
    UseModel,
    ModelFormat,
    ImportMlx,
    MlxFilesRequired,
    MlxUnavailable,
    MlxRuntimeHint,
    MlxInstallFailed,
    Appearance,
    Theme,
    ThemeForest,
    ThemeBlack,
    ThemeViolet,
    ThemeWhite,
    ThemeBeige,
    HighContrast,
    Motion,
    MotionOn,
    MotionSystem,
    MotionOff,
    SetupGuide,
    SetupModelTitle,
    SetupModelHint,
    SetupReadyHint,
    SetupSceneTitle,
    SetupSceneHint,
    SetupBack,
    SetupNext,
    SetupFinish,
    SetupStartHint,
    SetupChooseHint,
    SetupModelRequired,
    SetupStoryRequired,
    SetupFinishHint,
    SetupClose,
    SetupImportScene,
    SetupSceneTextFilter,
    SetupInvalidSceneText,
    SetupUseExample,
    GenerateCharacter,
    CharacterGuideHint,
    CharacterIdea,
    CharacterIdeaExample,
    CharacterGenerating,
    CharacterPreview,
    CharacterAccept,
    CharacterRetry,
    CharacterInvalid,
    CharacterLimit,
    RemoveCharacter,
    RemoveCharacterNamed,
    GenerateScene,
    SceneGuideHint,
    SceneIdea,
    SceneIdeaExample,
    SceneGenerating,
    ScenePreview,
    SceneAccept,
    SceneInvalid,
    DataFolderCreate,
    PortableSetupTitle,
    PortableDownloading,
    PortableDownloadPercent,
    PortableExtracting,
    PortableSetupError,
    HardwareTitle,
    HardwareDetecting,
    HardwareUnavailable,
    HardwareRefresh,
    HardwareCpu,
    HardwareRamAvailable,
    HardwareRamTotal,
    HardwareRamUnknown,
    HardwareVramAvailable,
    HardwareVramTotal,
    HardwareShared,
    HardwareMetalLimit,
    HardwareNoGpu,
    HardwareMethod,
    FitQ4,
    FitMemory,
    FitVulkan,
    FitMetal,
    FitCpu,
    FitSlowCpu,
    FitSplit,
    FitTight,
    FitTooLarge,
    FitHardwareUnknown,
    FitSizeUnknown,
    Language,
    Story,
    Scenario,
    Models,
    Navigation,
    YourStories,
    NewStory,
    You,
    StoredLocally,
    CloseMessage,
    ModelLoading,
    ModelReady,
    NoRunningModel,
    EditScenario,
    FirstTurn,
    Opening,
    SceneCharacters,
    CharacterNumber,
    Narrator,
    WritingReply,
    YourTurn,
    TurnPrompt,
    Stop,
    ConnectModel,
    RetryReply,
    ContinueStory,
    PlayingAs,
    NeedsLocalModel,
    ImportCard,
    CardFilter,
    CardSlotFull,
    ScenarioSaved,
    ScenarioIntro,
    Save,
    Scene,
    StoryTitle,
    ScenarioDescription,
    ScenarioPlaceholder,
    OpeningField,
    OpeningPlaceholder,
    YourRole,
    Name,
    Description,
    RolePlaceholder,
    Characters,
    CastIntro,
    ImportPngJson,
    CharacterCount,
    FromCard,
    CharacterDescription,
    CharacterPlaceholder,
    CharacterDetails,
    PersonalityTraits,
    CharacterSituation,
    FirstLine,
    DialogueExamples,
    CardInstructions,
    PostHistoryInstructions,
    BackToStory,
    ModelsIntro,
    ImportGguf,
    LocalLibrary,
    StopModel,
    ModelStopped,
    LibraryEmpty,
    LocalFile,
    Ready,
    Starting,
    RestartModel,
    StartModel,
    LaunchDevice,
    LaunchContextTokens,
    LaunchContextGoal,
    LaunchContextModelLimit,
    LaunchContextCapacity,
    LaunchContextExtra,
    LaunchContextPreferCpu,
    LaunchGpuBackend,
    LaunchRecommended,
    LaunchCpuFits,
    LaunchCpuLow,
    LaunchCpuUnknown,
    LaunchGpuFits,
    LaunchGpuSlow,
    LaunchGpuLow,
    LaunchGpuUnknown,
    LaunchMlxCpu,
    LaunchRunningMemory,
    LaunchCancel,
    FirstRunEngineHint,
    Downloading,
    Pause,
    DownloadPaused,
    HuggingFaceIntro,
    SearchHuggingFace,
    SearchPlaceholder,
    Search,
    LoadingCatalog,
    NoResults,
    Downloads,
    RefreshSearch,
    NoGgufFiles,
    Download,
    EngineSettings,
    Device,
    Cpu,
    Vulkan,
    Metal,
    ContextTokens,
    ReplyLimit,
    Temperature,
    GpuLayers,
    AllLayers,
    RestartHint,
    EngineInstallHint,
    ChooseFile,
    ChooseEngine,
    ImportLocalModel,
    GgufFilter,
    WindowsFilter,
    EnginePathSaved,
    ModelAdded,
    ModelStarted,
    StartupFailed,
    SaveFailed,
    UnexpectedError,
    EmptyReply,
    EngineConnectionLost,
    EngineExited,
    DataFolderMissing,
    DataLocked,
    ReadLibrary,
    CardTooLarge,
    InvalidCardJson,
    MissingCharacterName,
    DamagedPng,
    PngMetadataTooLarge,
    InvalidCardBase64,
    MissingPngCard,
    InvalidPngText,
    EngineLaunchFailed,
    EngineExitStatus,
    EngineTimeout,
    MissingTokenCount,
    ContextTooSmall,
    EngineRejected,
    InvalidEngineReply,
    EngineError,
    EngineChunkTooLarge,
    StreamInterrupted,
    EngineProcessEnded,
    EngineProcessGroup,
    EngineProcessAttach,
    RepoFormat,
    InvalidRepo,
    HfUnavailable,
    HfOpenFailed,
    UnknownRevision,
    FileOpenFailed,
    IncompleteGguf,
    WrongGgufVersion,
    UnreadableFilename,
    ChooseWeights,
    InvalidShardName,
    ManualEngineRequired,
    EngineDownloadFailed,
    ServiceRestricted,
    ServiceNotFound,
    ServiceRateLimited,
    MissingDownloadFolder,
    DownloadPathInUse,
    DownloadStartFailed,
    WrongDownloadRange,
    DownloadInterrupted,
    ChecksumMismatch,
}

type Catalog = HashMap<Key, &'static str>;

static CATALOGS: LazyLock<[Catalog; Language::ALL.len()]> = LazyLock::new(|| {
    Language::SOURCES.map(|(_, _, json)| serde_json::from_str(json).expect("bundled translations"))
});

impl Key {
    pub fn with(self, args: impl IntoIterator<Item = impl ToString>) -> Text {
        Text {
            key: self,
            args: args.into_iter().map(|arg| arg.to_string()).collect(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Text {
    key: Key,
    args: Vec<String>,
}

impl From<Key> for Text {
    fn from(key: Key) -> Self {
        Self {
            key,
            args: Vec::new(),
        }
    }
}

impl Text {
    pub fn from_error(error: &anyhow::Error) -> Self {
        error
            .downcast_ref::<Self>()
            .cloned()
            .unwrap_or_else(|| Key::UnexpectedError.with([format!("{error:#}")]))
    }

    pub fn render(&self, language: Language) -> String {
        let template = language.text(self.key);
        if self.args.is_empty() {
            return template.to_owned();
        }
        let mut parts = template.split('{');
        let mut result = parts.next().unwrap_or_default().to_owned();
        for part in parts {
            if let Some((index, tail)) = part.split_once('}')
                && let Ok(index) = index.parse::<usize>()
                && let Some(arg) = self.args.get(index)
            {
                result.push_str(arg);
                result.push_str(tail);
            } else {
                result.push('{');
                result.push_str(part);
            }
        }
        result
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.render(Language::English))
    }
}

impl std::error::Error for Text {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_the_same_messages_and_placeholders() {
        let placeholders = regex::Regex::new(r"\{\d+\}").unwrap();
        let indices = |value: &str| {
            let mut list: Vec<String> = placeholders
                .find_iter(value)
                .map(|matched| matched.as_str().into())
                .collect();
            list.sort_unstable();
            list
        };
        let english = &CATALOGS[Language::English as usize];
        for language in Language::ALL {
            let catalog = &CATALOGS[language as usize];
            assert_eq!(catalog.len(), english.len(), "{}", language.tag());
            for (key, text) in english {
                let translated = catalog[key];
                assert!(
                    !translated.trim().is_empty(),
                    "{key:?} in {}",
                    language.tag()
                );
                assert_eq!(
                    indices(text),
                    indices(translated),
                    "{key:?} in {}",
                    language.tag()
                );
            }
        }
    }

    #[test]
    fn formatting_does_not_interpret_placeholders_from_user_text() {
        let message = Key::PlayingAs.with(["{1}"]);
        assert_eq!(message.render(Language::English), "Playing as {1}");
        assert_eq!(message.render(Language::Japanese), "あなたの役：{1}");
    }

    #[test]
    fn contextual_errors_render_in_the_selected_language() {
        use anyhow::Context;

        let failure = Err::<(), _>(std::io::Error::from(std::io::ErrorKind::NotFound))
            .context(Key::FileOpenFailed.with(["test.gguf"]))
            .unwrap_err();
        let message = Text::from_error(&failure);
        assert_eq!(
            message.render(Language::English),
            "Could not open test.gguf."
        );
        assert_eq!(message.render(Language::Chinese), "无法打开 test.gguf。");
    }
}
