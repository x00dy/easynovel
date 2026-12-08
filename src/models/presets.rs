use super::{Lfs, Quant, RemoteFile};
use crate::story::{Model, ModelFormat};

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
    pub(super) fn matches_local(&self, model: &Model) -> bool {
        model.format == ModelFormat::Gguf
            && model.path.file_name().is_some_and(|name| name == self.file)
    }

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
        title: "Gemma 4 E2B Base",
        quantization: "Q4_K_M",
        uncensored: false,
        size: 3_427_861_984,
        parameters: 4_647_450_147,
        repo: "mradermacher/gemma-4-E2B-GGUF",
        revision: "8ac9604b5142320322af3b5dc0ab411ddff89343",
        file: "gemma-4-E2B.Q4_K_M.gguf",
        digest: "389c868898bffed97fd178646f88562cafecc6f60983a636bac53b131fd068a2",
    },
    Preset {
        title: "Gemma 4 E4B Base",
        quantization: "Q4_K_M",
        uncensored: false,
        size: 5_335_273_984,
        parameters: 7_518_069_290,
        repo: "mradermacher/gemma-4-E4B-GGUF",
        revision: "acfe21759f5a05011e51df074e8c69734def8956",
        file: "gemma-4-E4B.Q4_K_M.gguf",
        digest: "17434a48d7b466313d2f7249500448074138856faecf1c03cd83ad13ca63aa52",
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
