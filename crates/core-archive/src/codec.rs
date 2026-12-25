use serde::{Deserialize, Serialize};
use std::path::Path;

/// ZIP compression method IDs (PKWARE APPNOTE 4.4.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u16)]
pub enum CompressionMethod {
    Store = 0,
    Deflate = 8,
}

impl CompressionMethod {
    pub fn as_u16(self) -> u16 {
        self as u16
    }
}

/// Strategy for choosing between Store (0) and Deflate (8) per file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CodecPolicy {
    /// Store already-compressed media/archives (zero wasted CPU) and Deflate compressible files.
    #[default]
    Auto,
    /// Never compress (fastest, 0% Deflate CPU overhead).
    Store,
    /// Always Deflate non-empty files.
    Deflate,
}

/// Files smaller than this threshold are stored verbatim to avoid Deflate overhead.
const MIN_DEFLATE_SIZE: u64 = 64;

/// Extensions whose payloads are already entropy-coded; re-deflating them wastes CPU
/// and often enlarges the stream.
const PRECOMPRESSED_EXTENSIONS: &[&str] = &[
    // Images
    "jpg", "jpeg", "jpe", "jfif", "png", "gif", "webp", "heic", "heif", "avif", "jxl", "jp2",
    // Video
    "mp4", "m4v", "mkv", "mov", "webm", "avi", "wmv", "flv", "3gp", "3g2", "ts", "m2ts", "mpg",
    "mpeg", "ogv", // Audio
    "mp3", "aac", "m4a", "ogg", "opus", "flac", "wma", "amr", "ac3",
    // Archives & packages
    "zip", "7z", "rar", "gz", "tgz", "bz2", "tbz2", "xz", "txz", "zst", "lz4", "lzma", "cab", "apk",
    "apks", "xapk", "obb", "ipa", "dmg", "jar", "war", "ear", "whl", "deb", "rpm", "crx",
    "xpi", // Compressed documents & web fonts
    "pdf", "docx", "xlsx", "pptx", "odt", "ods", "odp", "epub", "woff", "woff2", "br",
    // Game / binary blobs commonly compressed
    "pak", "vpk", "unity3d", "bundle",
];

/// Smart codec selector for streaming ZIP64 packing.
#[derive(Debug, Clone, Copy)]
pub struct SmartCodec {
    pub policy: CodecPolicy,
    /// Deflate level `1..=9` (default `3`: high throughput with strong compression ratio).
    pub deflate_level: u32,
}

impl Default for SmartCodec {
    fn default() -> Self {
        Self {
            policy: CodecPolicy::Auto,
            deflate_level: 3,
        }
    }
}

impl SmartCodec {
    pub fn choose(&self, path: &Path, size_hint: Option<u64>) -> CompressionMethod {
        if let Some(sz) = size_hint {
            if sz < MIN_DEFLATE_SIZE {
                return CompressionMethod::Store;
            }
        }

        match self.policy {
            CodecPolicy::Store => CompressionMethod::Store,
            CodecPolicy::Deflate => CompressionMethod::Deflate,
            CodecPolicy::Auto => {
                if is_precompressed_path(path) {
                    CompressionMethod::Store
                } else {
                    CompressionMethod::Deflate
                }
            }
        }
    }

    pub fn flate2_compression(&self) -> flate2::Compression {
        flate2::Compression::new(self.deflate_level.clamp(1, 9))
    }
}

pub fn is_precompressed_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
        return false;
    };
    let lower = ext.to_ascii_lowercase();
    PRECOMPRESSED_EXTENSIONS.contains(&lower.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smart_codec_auto_detects_media_vs_text() {
        let codec = SmartCodec::default();
        assert_eq!(
            codec.choose(Path::new("DCIM/IMG_001.JPG"), Some(4_000_000)),
            CompressionMethod::Store
        );
        assert_eq!(
            codec.choose(Path::new("backup/video.mp4"), Some(50_000_000)),
            CompressionMethod::Store
        );
        assert_eq!(
            codec.choose(Path::new("logs/crash.txt"), Some(4096)),
            CompressionMethod::Deflate
        );
        assert_eq!(
            codec.choose(Path::new("tiny.txt"), Some(12)),
            CompressionMethod::Store
        );
    }
}
