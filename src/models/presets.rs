use super::{Lfs, Quant, RemoteFile};
use crate::story::ModelFormat;

pub struct Preset {
    pub title: &'static str,
    pub quantization: &'static str,
    pub uncensored: bool,
    pub size: u64,
    pub parameters: u64,
    repo: &'static str,
    revision: &'static str,
    file: &'static str,
    digest: &'static str,
}

impl Preset {
    pub fn quant(&self) -> Quant {
        Quant {
            name: self.file.to_owned(),
            size: Some(self.size),
            parameters: Some(self.parameters),
            format: ModelFormat::Gguf,
            repo: self.repo.to_owned(),
            revision: self.revision.to_owned(),
            files: vec![RemoteFile {
                rfilename: self.file.to_owned(),
                size: Some(self.size),
                lfs: Some(Lfs {
                    sha256: Some(self.digest.to_owned()),
                    size: Some(self.size),
                }),
            }],
        }
    }
}

pub const PRESETS: [Preset; 4] = [
    Preset {
        title: "Gemma 4 E2B IT",
        quantization: "Q4_K_M",
        uncensored: false,
        size: 3_106_738_272,
        parameters: 4_647_450_147,
        repo: "unsloth/gemma-4-E2B-it-GGUF",
        revision: "0314792d7f1f7e229411f620751375812bb9faf2",
        file: "gemma-4-E2B-it-Q4_K_M.gguf",
        digest: "740185b21d22ceb83a11c3aa62ad5842ef32c70f6096d756bbee85a1e4ec34b8",
    },
    Preset {
        title: "Gemma 4 E4B IT",
        quantization: "Q4_K_M",
        uncensored: false,
        size: 4_977_171_584,
        parameters: 7_518_069_290,
        repo: "unsloth/gemma-4-E4B-it-GGUF",
        revision: "bfc15c382204943c3a8fff0c750b94ae2364d7a3",
        file: "gemma-4-E4B-it-Q4_K_M.gguf",
        digest: "85a896a047553e842f25297ee5b031d64ff30147d9c4af17b1e4b394cd1fab87",
    },
    Preset {
        title: "Gemma 4 E2B Uncensored · HauhauCS",
        quantization: "Q4_K_P",
        uncensored: true,
        size: 3_450_277_824,
        parameters: 4_647_450_147,
        repo: "HauhauCS/Gemma-4-E2B-Uncensored-HauhauCS-Aggressive",
        revision: "da8593c3e407afcd3e7da94ff2d69d77e2a28a48",
        file: "Gemma-4-E2B-Uncensored-HauhauCS-Aggressive-Q4_K_P.gguf",
        digest: "aa866c1e514468f3d0f33971679d63c11b7c9c47acddd1cc5785fc467e52c21d",
    },
    Preset {
        title: "Gemma 4 E4B Uncensored · HauhauCS",
        quantization: "Q4_K_M",
        uncensored: true,
        size: 5_335_285_728,
        parameters: 7_518_069_290,
        repo: "HauhauCS/Gemma-4-E4B-Uncensored-HauhauCS-Aggressive",
        revision: "45b6a334b4bcd1d7f37179df58b3b1d66a184e5d",
        file: "Gemma-4-E4B-Uncensored-HauhauCS-Aggressive-Q4_K_M.gguf",
        digest: "d0027dd3a9128d9323e9f282c8bf010a8526c46477584535991dc1a869b56e96",
    },
];
