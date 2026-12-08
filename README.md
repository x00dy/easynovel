# EasyNovel

EasyNovel is a desktop app for local AI roleplay. It brings model discovery, character setup, and storytelling into one window. It sets up the local inference engine for you and keeps conversations on your computer.

## Features

- **Local models.** Search Hugging Face, download a GGUF variant, or import a file you already have. EasyNovel manages KoboldCpp and supports model families such as Qwen, Gemma, Llama, and Mistral.
- **Hardware guidance.** See estimated memory requirements before downloading a model. Recommendations factor in available RAM, VRAM, and context length, and suggest CPU, GPU, or a split between the two.
- **Gemma presets.** The setup guide and model library offer Gemma 4 E2B Base and E4B Base in Q4_K_M, plus HauhauCS Uncensored Aggressive E2B in Q4_K_P and E4B in Q4_K_M. Recommendations update when you change the context length.
- **Scenarios and character cards.** Write a scenario, define your own role, and add up to 12 characters for the model to play. Import PNG or JSON Character Cards, including portraits embedded in PNGs.
- **Guided setup and drafting.** Follow the first-run guide, then use your local model to draft scenes or characters for review. Use **Remove** on a character and save the scenario to update the cast.
- **Local translation.** Translate your scenario and character cards into one of eight languages. You can include existing dialogue and review the translation before saving.
- **Local story history.** Replies stream as they’re generated. Stories, settings, and portraits are saved locally, so you can reopen a story and continue.
- **Eight interface languages.** English is the default. Ukrainian, Polish, Japanese, Spanish, Brazilian Portuguese, Simplified Chinese, and Russian are also available.
- **Portable Windows x64 build.** Start from a single executable. The app creates an adjacent data folder and downloads KoboldCpp or a local WebView2 runtime when needed.

## Get started on Windows

Download [EasyNovel-Portable.exe](https://github.com/x00dy/easynovel/releases/latest/download/EasyNovel-Portable.exe) for Windows x64. You can also build it from PowerShell with Rust’s MSVC toolchain, the Visual C++ Build Tools, and the Windows SDK.

```powershell
.\scripts\build-portable.ps1
```

Run `EasyNovel-Portable.exe` from a writable local folder. New installations create an `EasyNovel-data` folder next to the executable. To upgrade an older installation, put the new executable beside the existing `EasyNovell-data` folder so the app can reopen it. To move your setup, take the executable and its data folder together. Imported GGUFs outside that folder and the executable’s directory stay at their original paths.

1. On first launch, choose a suggested model, search Hugging Face, or import your own model. Select **Start model** and wait for it to load.
2. Write, generate, or import a scene and add any characters you want. Select **Start story** to save the scenario and enter your first move.

Reopen the **Setup guide** from the sidebar. Once the model and runtime files are ready, you can play offline. **Appearance** offers themes, high contrast, and controls for page transitions and smooth story scrolling. These preferences are saved locally.

With a local model running, select **Generate scene** to draft a title, setting, and opening from a prompt. Select **Generate character** to draft a cast member from the current scenario and an optional idea. Review the preview, apply it, and save the scenario.

## Build and platform notes

- `cargo build --release --locked` builds the standard Windows app at `target/release/easynovel.exe`. It uses the system WebView2 Runtime.
- The portable build uses the system WebView2 Runtime when available and downloads a local Fixed Version runtime when required. Run `.\EasyNovel-Portable.exe --local-webview` to prepare it before moving to another PC. [Microsoft WebView2 distribution guide](https://learn.microsoft.com/microsoft-edge/webview2/concepts/distribution#the-fixed-version-runtime-distribution-mode)
- **Start model** estimates the context length that fits on each device and lets you adjust it before launch. EasyNovel aims for 24,576 tokens for long stories and can recommend CPU if it can fit a longer context than the GPU. On Windows, CUDA uses the managed RTX build of KoboldCpp, while CPU and Vulkan use the no-CUDA build.
- **Engine settings** offers context windows up to 131,072 tokens. The usable length depends on the model and available memory.
- On Apple Silicon, select **MLX** next to the Hugging Face search field or import a local MLX model folder. The first launch of an MLX model installs a private MLX-LM runtime. You can still use GGUF with KoboldCpp and Metal.
- To package for macOS 14 or later on an Apple Silicon Mac, install the Rust and Xcode command-line tools and run `bash scripts/build-macos.sh`. The script produces `dist/EasyNovel-macOS-arm64.zip` with an ad hoc-signed `.app`.
