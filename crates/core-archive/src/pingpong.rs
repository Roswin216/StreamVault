use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread::{self, JoinHandle};

use crate::error::{ArchiveError, Result};
use crate::manifest::{to_hex_lower, SegmentRecord};

/// Minimum allowed segment buffer size (64 bytes, allowing tiny multi-segment unit tests).
pub const MIN_SEGMENT_SIZE: usize = 64;

/// Consumer interface for completed RAM segments from [`PingPongWriter`].
///
/// Implement this trait to write segments to disk ([`DiskSegmentSink`]), discard them for
/// zero-disk benchmarking ([`DiscardSegmentSink`]), or stream them directly from RAM to
/// Telegram via `upload.saveBigFilePart` in Phase 2.
pub trait SegmentSink: Send + 'static {
    /// Handle one completed segment buffer.
    ///
    /// - `index`: 1-based segment sequence number.
    /// - `offset`: starting byte offset in the logical archive stream.
    /// - `data`: immutable view of the RAM segment buffer.
    /// - `sha256`: pre-computed lowercase hex SHA-256 of `data`.
    ///
    /// Returns an optional target identifier (such as segment filename or remote message ID).
    fn on_segment(
        &mut self,
        index: u32,
        offset: u64,
        data: &[u8],
        sha256: &str,
    ) -> Result<Option<String>>;
}

/// Summary returned when [`PingPongWriter::finish`] completes cleanly.
#[derive(Debug, Clone)]
pub struct PingPongSummary {
    pub segments: Vec<SegmentRecord>,
    pub total_bytes: u64,
    pub total_sha256: String,
}

struct FilledSegment {
    index: u32,
    offset: u64,
    buffer: Vec<u8>,
}

/// Double-buffered RAM writer that pipelines archive production and segment consumption
/// with strictly bounded memory (`2 * segment_size`) and zero per-segment heap allocations.
///
/// While the producer thread fills Buffer A, the consumer thread hashes and flushes Buffer B
/// (to disk or Telegram) in parallel, then clears Buffer B and recycles it back to the producer.
pub struct PingPongWriter {
    segment_size: usize,
    active: Vec<u8>,
    next_index: u32,
    next_offset: u64,
    full_tx: Option<SyncSender<FilledSegment>>,
    empty_rx: Receiver<Vec<u8>>,
    consumer_handle: Option<JoinHandle<Result<PingPongSummary>>>,
    failed: bool,
}

impl PingPongWriter {
    pub fn new<S: SegmentSink>(segment_size: usize, mut sink: S) -> Result<Self> {
        if segment_size < MIN_SEGMENT_SIZE {
            return Err(ArchiveError::InvalidConfig(format!(
                "segment_size ({segment_size}) must be at least {MIN_SEGMENT_SIZE} bytes"
            )));
        }

        // Bounded channels of depth 2 match our exact pool of 2 reusable RAM buffers.
        let (full_tx, full_rx) = mpsc::sync_channel::<FilledSegment>(2);
        let (empty_tx, empty_rx) = mpsc::sync_channel::<Vec<u8>>(2);

        // Pre-allocate exactly two RAM buffers once; both are recycled until finish().
        let buf_a = Vec::with_capacity(segment_size);
        let buf_b = Vec::with_capacity(segment_size);
        empty_tx.send(buf_b).map_err(|_| {
            ArchiveError::SinkFailed("failed to prime ping-pong buffer pool".into())
        })?;

        let consumer_handle = thread::Builder::new()
            .name("streamvault-pingpong-consumer".into())
            .spawn(move || -> Result<PingPongSummary> {
                let mut total_hasher = Sha256::new();
                let mut total_bytes: u64 = 0;
                let mut segments = Vec::new();

                while let Ok(mut seg) = full_rx.recv() {
                    let len = seg.buffer.len() as u64;
                    let seg_sha = to_hex_lower(&Sha256::digest(&seg.buffer));
                    total_hasher.update(&seg.buffer);
                    total_bytes += len;

                    let target = sink.on_segment(seg.index, seg.offset, &seg.buffer, &seg_sha)?;
                    let telegram_msg_id = target
                        .as_deref()
                        .and_then(|t| t.strip_prefix("tg:"))
                        .and_then(|rest| rest.split(':').next())
                        .and_then(|id| id.parse::<i32>().ok());
                    segments.push(SegmentRecord {
                        index: seg.index,
                        offset: seg.offset,
                        size: len,
                        sha256: seg_sha,
                        target,
                        telegram_msg_id,
                    });

                    // Recycle the buffer back to the producer without freeing its capacity.
                    seg.buffer.clear();
                    let _ = empty_tx.send(seg.buffer);
                }

                let total_sha256 = to_hex_lower(&total_hasher.finalize());
                Ok(PingPongSummary {
                    segments,
                    total_bytes,
                    total_sha256,
                })
            })
            .map_err(ArchiveError::Io)?;

        Ok(Self {
            segment_size,
            active: buf_a,
            next_index: 1,
            next_offset: 0,
            full_tx: Some(full_tx),
            empty_rx,
            consumer_handle: Some(consumer_handle),
            failed: false,
        })
    }

    /// Flush the current full buffer to the consumer and swap in the recycled companion buffer.
    fn swap_full_buffer(&mut self) -> io::Result<()> {
        let seg_len = self.active.len() as u64;
        let filled = FilledSegment {
            index: self.next_index,
            offset: self.next_offset,
            buffer: std::mem::take(&mut self.active),
        };
        self.next_index += 1;
        self.next_offset += seg_len;

        let tx = self.full_tx.as_ref().ok_or_else(|| {
            io::Error::new(io::ErrorKind::BrokenPipe, "ping-pong writer already closed")
        })?;

        if tx.send(filled).is_err() {
            self.failed = true;
            return Err(self.take_consumer_error_as_io());
        }

        match self.empty_rx.recv() {
            Ok(recycled) => {
                self.active = recycled;
                Ok(())
            }
            Err(_) => {
                self.failed = true;
                Err(self.take_consumer_error_as_io())
            }
        }
    }

    fn take_consumer_error_as_io(&mut self) -> io::Error {
        // Close full_tx first so consumer cannot block if still alive.
        self.full_tx.take();
        if let Some(handle) = self.consumer_handle.take() {
            match handle.join() {
                Ok(Err(ArchiveError::Cancelled)) => {
                    io::Error::new(io::ErrorKind::Interrupted, ArchiveError::Cancelled)
                }
                Ok(Err(err)) => io::Error::other(err),
                Ok(Ok(_)) => io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "ping-pong consumer exited unexpectedly",
                ),
                Err(_) => io::Error::other("ping-pong consumer thread panicked"),
            }
        } else {
            io::Error::new(io::ErrorKind::BrokenPipe, "ping-pong consumer terminated")
        }
    }

    /// Flush any remaining partial segment, wait for the consumer thread to finish,
    /// and return segment records plus whole-stream SHA-256.
    pub fn finish(mut self) -> Result<PingPongSummary> {
        if !self.active.is_empty() && !self.failed {
            let seg_len = self.active.len() as u64;
            let filled = FilledSegment {
                index: self.next_index,
                offset: self.next_offset,
                buffer: std::mem::take(&mut self.active),
            };
            self.next_index += 1;
            self.next_offset += seg_len;

            if let Some(tx) = self.full_tx.as_ref() {
                // Ignore send failure here; joining the consumer handle below surfaces the real error.
                let _ = tx.send(filled);
            }
        }

        // Dropping full_tx signals EOF to the consumer loop.
        self.full_tx.take();

        if let Some(handle) = self.consumer_handle.take() {
            match handle.join() {
                Ok(res) => res,
                Err(_) => Err(ArchiveError::SinkFailed(
                    "ping-pong consumer thread panicked".into(),
                )),
            }
        } else {
            Err(ArchiveError::SinkFailed(
                "ping-pong consumer already terminated due to earlier error".into(),
            ))
        }
    }
}

impl Write for PingPongWriter {
    fn write(&mut self, mut buf: &[u8]) -> io::Result<usize> {
        let total = buf.len();
        while !buf.is_empty() {
            let room = self.segment_size - self.active.len();
            let take = buf.len().min(room);
            self.active.extend_from_slice(&buf[..take]);
            buf = &buf[take..];

            if self.active.len() == self.segment_size {
                self.swap_full_buffer()?;
            }
        }
        Ok(total)
    }

    fn flush(&mut self) -> io::Result<()> {
        // Segment boundaries are fixed by segment_size; final partial flush happens in finish().
        Ok(())
    }
}

impl Drop for PingPongWriter {
    fn drop(&mut self) {
        self.full_tx.take();
        if let Some(handle) = self.consumer_handle.take() {
            let _ = handle.join();
        }
    }
}

/// Optional notification callback invoked after each segment is processed `(index, bytes, sha256)`.
pub type SegmentCallback = Box<dyn FnMut(u32, u64, &str) + Send>;

/// Sink that writes each RAM segment directly to `<output_dir>/<base_name>.zip.<001..N>`.
///
/// Using `.zip.001` naming keeps compatibility with 7-Zip split archives while allowing
/// StreamVault's own segmented extractor and verifier to operate directly on parts.
pub struct DiskSegmentSink {
    output_dir: PathBuf,
    base_name: String,
    on_segment_written: Option<SegmentCallback>,
}

impl DiskSegmentSink {
    pub fn new(output_dir: PathBuf, base_name: String) -> Result<Self> {
        fs::create_dir_all(&output_dir)?;
        Ok(Self {
            output_dir,
            base_name,
            on_segment_written: None,
        })
    }

    pub fn with_callback<F>(mut self, cb: F) -> Self
    where
        F: FnMut(u32, u64, &str) + Send + 'static,
    {
        self.on_segment_written = Some(Box::new(cb));
        self
    }

    pub fn segment_filename(base_name: &str, index: u32) -> String {
        format!("{base_name}.zip.{index:03}")
    }
}

impl SegmentSink for DiskSegmentSink {
    fn on_segment(
        &mut self,
        index: u32,
        _offset: u64,
        data: &[u8],
        sha256: &str,
    ) -> Result<Option<String>> {
        let filename = Self::segment_filename(&self.base_name, index);
        let path = self.output_dir.join(&filename);
        let mut file = File::create(&path)?;
        file.write_all(data)?;
        file.flush()?;

        if let Some(cb) = self.on_segment_written.as_mut() {
            cb(index, data.len() as u64, sha256);
        }
        Ok(Some(filename))
    }
}

/// Zero-disk sink for benchmarking or validating a streaming pack without writing any segment files.
pub struct DiscardSegmentSink {
    on_segment_seen: Option<SegmentCallback>,
}

impl DiscardSegmentSink {
    pub fn new() -> Self {
        Self {
            on_segment_seen: None,
        }
    }

    pub fn with_callback<F>(mut self, cb: F) -> Self
    where
        F: FnMut(u32, u64, &str) + Send + 'static,
    {
        self.on_segment_seen = Some(Box::new(cb));
        self
    }
}

impl Default for DiscardSegmentSink {
    fn default() -> Self {
        Self::new()
    }
}

impl SegmentSink for DiscardSegmentSink {
    fn on_segment(
        &mut self,
        index: u32,
        _offset: u64,
        data: &[u8],
        sha256: &str,
    ) -> Result<Option<String>> {
        if let Some(cb) = self.on_segment_seen.as_mut() {
            cb(index, data.len() as u64, sha256);
        }
        Ok(None)
    }
}

/// Sink decorator that transparently applies per-segment AES-256-GCM encryption before
/// forwarding ciphertext bytes to any inner [`SegmentSink`] (disk or Telegram).
pub struct EncryptingSegmentSink<S: SegmentSink> {
    inner: S,
    crypto: crate::crypto::SegmentCrypto,
}

impl<S: SegmentSink> EncryptingSegmentSink<S> {
    pub fn new(inner: S, crypto: crate::crypto::SegmentCrypto) -> Self {
        Self { inner, crypto }
    }
}

impl<S: SegmentSink> SegmentSink for EncryptingSegmentSink<S> {
    fn on_segment(
        &mut self,
        index: u32,
        offset: u64,
        data: &[u8],
        sha256: &str,
    ) -> Result<Option<String>> {
        let ciphertext = self.crypto.encrypt_segment(index, data)?;
        self.inner.on_segment(index, offset, &ciphertext, sha256)
    }
}

/// In-memory sink collecting segment bytes into a shared vector (primarily for tests).
pub struct MemorySegmentSink {
    out: std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>,
}

impl MemorySegmentSink {
    pub fn new() -> (Self, std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>) {
        let out = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        (Self { out: out.clone() }, out)
    }
}

impl SegmentSink for MemorySegmentSink {
    fn on_segment(
        &mut self,
        index: u32,
        _offset: u64,
        data: &[u8],
        _sha256: &str,
    ) -> Result<Option<String>> {
        let mut guard = self
            .out
            .lock()
            .map_err(|_| ArchiveError::SinkFailed("memory sink mutex poisoned".into()))?;
        guard.push(data.to_vec());
        Ok(Some(format!("mem.{index:03}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pingpong_splits_and_hashes_accurately() {
        let (sink, collected) = MemorySegmentSink::new();
        let mut writer = PingPongWriter::new(100, sink).unwrap();

        let payload: Vec<u8> = (0..355u32).map(|i| (i % 251) as u8).collect();
        writer.write_all(&payload).unwrap();
        let summary = writer.finish().unwrap();

        assert_eq!(summary.total_bytes, 355);
        assert_eq!(summary.segments.len(), 4);
        assert_eq!(summary.segments[0].size, 100);
        assert_eq!(summary.segments[1].size, 100);
        assert_eq!(summary.segments[2].size, 100);
        assert_eq!(summary.segments[3].size, 55);
        assert_eq!(summary.segments[3].offset, 300);

        let expected_sha = to_hex_lower(&Sha256::digest(&payload));
        assert_eq!(summary.total_sha256, expected_sha);

        let rejoined: Vec<u8> = collected
            .lock()
            .unwrap()
            .iter()
            .flat_map(|s| s.iter().copied())
            .collect();
        assert_eq!(rejoined, payload);
    }

    #[test]
    fn pingpong_propagates_sink_errors_without_deadlock() {
        struct FailingSink;
        impl SegmentSink for FailingSink {
            fn on_segment(
                &mut self,
                index: u32,
                _offset: u64,
                _data: &[u8],
                _sha256: &str,
            ) -> Result<Option<String>> {
                if index == 2 {
                    return Err(ArchiveError::SinkFailed("simulated upload timeout".into()));
                }
                Ok(None)
            }
        }

        let mut writer = PingPongWriter::new(64, FailingSink).unwrap();
        let big = vec![0xABu8; 64 * 10];
        let write_res = writer.write_all(&big);
        let finish_res = writer.finish();
        assert!(write_res.is_err() || finish_res.is_err());
    }
}
