// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Disk-backed progressive streaming buffer bridging async HTTP range/stream downloads
//! directly into Symphonia's synchronous `MediaSource` decoder with zero full-track RAM
//! allocation, instant cancellation wakeup, and cross-platform atomic finalization
//! (safe on both POSIX and Windows NTFS).

use crate::perf::CancelToken;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use symphonia::core::io::MediaSource;
use tokio::sync::Notify;

pub struct ProgressiveBuffer {
    part_path: PathBuf,
    final_path: PathBuf,
    written: AtomicU64,
    total: AtomicU64,
    first_byte_ms_bits: AtomicU64,
    complete: AtomicBool,
    failed: AtomicBool,
    finalized: AtomicBool,
    active_readers: AtomicUsize,
    error: Mutex<Option<String>>,
    cancel: Mutex<CancelToken>,
    state_mu: Mutex<()>,
    state_cv: Condvar,
    async_notify: Notify,
}

impl ProgressiveBuffer {
    pub fn new(part_path: PathBuf, final_path: PathBuf, cancel: CancelToken) -> Arc<Self> {
        Arc::new(Self {
            part_path,
            final_path,
            written: AtomicU64::new(0),
            total: AtomicU64::new(0),
            first_byte_ms_bits: AtomicU64::new(0.0f64.to_bits()),
            complete: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            finalized: AtomicBool::new(false),
            active_readers: AtomicUsize::new(0),
            error: Mutex::new(None),
            cancel: Mutex::new(cancel),
            state_mu: Mutex::new(()),
            state_cv: Condvar::new(),
            async_notify: Notify::new(),
        })
    }

    fn current_cancel(&self) -> CancelToken {
        self.cancel
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Replaces the cooperative cancellation token (used when promoting a prefetch buffer
    /// from an older track's token to the newly active track's fresh token).
    pub fn set_cancel(&self, next: CancelToken) {
        *self.cancel.lock().unwrap_or_else(|e| e.into_inner()) = next;
        let _g = self.state_mu.lock().unwrap_or_else(|e| e.into_inner());
        self.state_cv.notify_all();
        self.async_notify.notify_waiters();
    }

    pub fn part_path(&self) -> &Path {
        &self.part_path
    }

    pub fn final_path(&self) -> &Path {
        &self.final_path
    }

    pub fn is_complete(&self) -> bool {
        self.complete.load(Ordering::Acquire)
    }

    pub fn is_failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_cancelled()
    }

    pub fn bytes_written(&self) -> u64 {
        self.written.load(Ordering::Acquire)
    }

    pub fn total_bytes(&self) -> u64 {
        self.total.load(Ordering::Acquire)
    }

    pub fn buffer_ratio(&self) -> f32 {
        if self.is_complete() {
            return 1.0;
        }
        let w = self.bytes_written();
        let t = self.total_bytes();
        if t > 0 {
            (w as f64 / t as f64).clamp(0.0, 1.0) as f32
        } else if w > 0 {
            0.25
        } else {
            0.0
        }
    }

    pub fn set_total(&self, total: u64) {
        self.total.store(total, Ordering::Release);
    }

    pub fn record_first_byte_ms(&self, ms: f64) {
        if ms.is_finite() && ms > 0.0 {
            let cur = f64::from_bits(self.first_byte_ms_bits.load(Ordering::Acquire));
            if cur == 0.0 {
                self.first_byte_ms_bits
                    .store(ms.to_bits(), Ordering::Release);
            }
        }
    }

    pub fn first_byte_ms(&self) -> f64 {
        f64::from_bits(self.first_byte_ms_bits.load(Ordering::Acquire))
    }

    pub fn record_written(&self, bytes_written: u64) {
        self.written.fetch_max(bytes_written, Ordering::Release);
        let _g = self.state_mu.lock().unwrap_or_else(|e| e.into_inner());
        self.state_cv.notify_all();
        self.async_notify.notify_waiters();
    }

    pub fn mark_complete(&self) -> bool {
        let w = self.written.load(Ordering::Acquire);
        let t = self.total.load(Ordering::Acquire);
        if t > 0 && w < t {
            tracing::warn!(
                "Refusing to mark truncated progressive download complete ({w} < {t} bytes)"
            );
            self.mark_failed(format!("truncated download ({w}/{t} bytes)"));
            return false;
        }
        if t == 0 && w > 0 {
            self.total.store(w, Ordering::Release);
        }
        self.complete.store(true, Ordering::Release);
        self.try_finalize();
        let _g = self.state_mu.lock().unwrap_or_else(|e| e.into_inner());
        self.state_cv.notify_all();
        self.async_notify.notify_waiters();
        true
    }

    pub fn mark_failed(&self, message: String) {
        if self.complete.load(Ordering::Acquire) {
            return;
        }
        *self.error.lock().unwrap_or_else(|e| e.into_inner()) = Some(message);
        self.failed.store(true, Ordering::Release);
        if self.active_readers.load(Ordering::Acquire) == 0 {
            let _ = std::fs::remove_file(&self.part_path);
        }
        let _g = self.state_mu.lock().unwrap_or_else(|e| e.into_inner());
        self.state_cv.notify_all();
        self.async_notify.notify_waiters();
    }

    /// Cleans up an incomplete buffer when its writer future is dropped/aborted.
    pub fn mark_aborted_if_incomplete(&self) {
        if !self.is_complete() && !self.is_failed() {
            self.mark_failed("download aborted".into());
        }
    }

    pub fn last_error(&self) -> Option<String> {
        self.error.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn active_path(&self) -> &Path {
        if self.finalized.load(Ordering::Acquire) && self.final_path.exists() {
            &self.final_path
        } else {
            &self.part_path
        }
    }

    fn try_finalize(&self) {
        if !self.complete.load(Ordering::Acquire)
            || self.failed.load(Ordering::Acquire)
            || self.finalized.load(Ordering::Acquire)
        {
            return;
        }
        // On Windows, renaming an open handle fails without FILE_SHARE_DELETE; deferring rename
        // until active readers drop keeps both POSIX and Windows NTFS 100% safe.
        #[cfg(windows)]
        if self.active_readers.load(Ordering::Acquire) > 0 {
            return;
        }
        if self.part_path.exists() {
            if self
                .finalized
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
                && std::fs::rename(&self.part_path, &self.final_path).is_err()
            {
                self.finalized.store(false, Ordering::Release);
            }
        } else if self.final_path.exists() {
            self.finalized.store(true, Ordering::Release);
        }
    }

    /// Waits asynchronously until at least `target_bytes` are on disk, download completes,
    /// fails, or cancellation fires.
    pub async fn wait_for_bytes(&self, target_bytes: u64) -> Result<(), String> {
        loop {
            let cancel = self.current_cancel();
            let notified = self.async_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if cancel.is_cancelled() {
                return Err("cancelled".into());
            }
            if self.is_failed() {
                return Err(self
                    .last_error()
                    .unwrap_or_else(|| "progressive download failed".into()));
            }
            if self.is_complete() || self.bytes_written() >= target_bytes {
                return Ok(());
            }
            tokio::select! {
                _ = notified => {}
                _ = cancel.cancelled() => return Err("cancelled".into()),
                _ = tokio::time::sleep(Duration::from_millis(25)) => {}
            }
        }
    }

    pub fn open_reader(self: &Arc<Self>) -> io::Result<ProgressiveReader> {
        self.open_reader_inner(self.is_complete())
    }

    /// Opens a seekable reader (used for explicit user seeks or non-zero initial offsets).
    /// Initial playback uses `open_reader()` so Symphonia's `isomp4` demuxer stops at the
    /// first `sidx`/`mdat` atom instead of scanning to EOF before emitting PCM frame #1.
    pub fn open_seekable_reader(self: &Arc<Self>) -> io::Result<ProgressiveReader> {
        self.open_reader_inner(true)
    }

    fn open_reader_inner(self: &Arc<Self>, seekable: bool) -> io::Result<ProgressiveReader> {
        self.active_readers.fetch_add(1, Ordering::AcqRel);
        let path = self.active_path().to_path_buf();
        let file = open_shared_read(&path).or_else(|e| {
            // Handle rare race where POSIX rename completed between active_path() and open()
            if self.final_path.exists() {
                open_shared_read(&self.final_path)
            } else {
                Err(e)
            }
        });
        match file {
            Ok(f) => Ok(ProgressiveReader {
                buf: self.clone(),
                file: f,
                pos: 0,
                seekable,
            }),
            Err(e) => {
                self.active_readers.fetch_sub(1, Ordering::AcqRel);
                Err(e)
            }
        }
    }
}

fn open_shared_read(path: &Path) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE
        opts.share_mode(0x01 | 0x02 | 0x04);
    }
    opts.open(path)
}

/// Synchronous `Read + Seek + MediaSource` reader for Symphonia that blocks only when
/// catching up to the async writer and exits immediately on EOF, error, or cancellation.
pub struct ProgressiveReader {
    buf: Arc<ProgressiveBuffer>,
    file: File,
    pos: u64,
    seekable: bool,
}

impl Drop for ProgressiveReader {
    fn drop(&mut self) {
        let prev = self.buf.active_readers.fetch_sub(1, Ordering::AcqRel);
        if prev == 1 {
            if self.buf.is_complete() && !self.buf.is_failed() {
                self.buf.try_finalize();
            } else if self.buf.is_failed() || self.buf.is_cancelled() {
                let _ = std::fs::remove_file(&self.buf.part_path);
            }
        }
    }
}

impl Read for ProgressiveReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        let mut zero_reads = 0u32;
        loop {
            if self.buf.is_cancelled() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "track cancelled",
                ));
            }
            let written = self.buf.bytes_written();
            if self.pos < written {
                let avail = (written - self.pos).min(out.len() as u64) as usize;
                self.file.seek(SeekFrom::Start(self.pos))?;
                let n = self.file.read(&mut out[..avail])?;
                if n > 0 {
                    self.pos += n as u64;
                    return Ok(n);
                }
                zero_reads += 1;
                if zero_reads >= 5 {
                    return Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "progressive file shorter than recorded byte count",
                    ));
                }
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
            if self.buf.is_complete() {
                // Re-read once more if final bytes flushed right before complete flag
                let final_len = self.buf.bytes_written();
                if self.pos < final_len {
                    continue;
                }
                return Ok(0);
            }
            if self.buf.is_failed() {
                return Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    self.buf
                        .last_error()
                        .unwrap_or_else(|| "stream download failed".into()),
                ));
            }
            let g = self.buf.state_mu.lock().unwrap_or_else(|e| e.into_inner());
            if self.buf.bytes_written() <= self.pos
                && !self.buf.is_complete()
                && !self.buf.is_failed()
                && !self.buf.is_cancelled()
            {
                let _ = self.buf.state_cv.wait_timeout(g, Duration::from_millis(25));
            }
        }
    }
}

impl Seek for ProgressiveReader {
    fn seek(&mut self, style: SeekFrom) -> io::Result<u64> {
        let target: i128 = match style {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::Current(delta) => self.pos as i128 + delta as i128,
            SeekFrom::End(delta) => {
                let len = self.buf.total_bytes();
                let effective = if len > 0 {
                    len
                } else if self.buf.is_complete() {
                    self.buf.bytes_written()
                } else {
                    return Err(io::Error::new(
                        io::ErrorKind::Unsupported,
                        "stream total length unknown",
                    ));
                };
                effective as i128 + delta as i128
            }
        };
        if target < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid seek before start of stream",
            ));
        }
        let target_u64 = target as u64;
        // Wait only when seeking past the downloaded cursor inside a growing file;
        // exit promptly on cancel/fail/EOF.
        while target_u64 > self.buf.bytes_written()
            && !self.buf.is_complete()
            && !self.buf.is_failed()
            && !self.buf.is_cancelled()
        {
            let g = self.buf.state_mu.lock().unwrap_or_else(|e| e.into_inner());
            if target_u64 > self.buf.bytes_written()
                && !self.buf.is_complete()
                && !self.buf.is_failed()
                && !self.buf.is_cancelled()
            {
                let _ = self.buf.state_cv.wait_timeout(g, Duration::from_millis(25));
            }
        }
        if self.buf.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "seek cancelled"));
        }
        if self.buf.is_failed() {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                self.buf
                    .last_error()
                    .unwrap_or_else(|| "stream download failed".into()),
            ));
        }
        let known_total = {
            let t = self.buf.total_bytes();
            if t > 0 {
                Some(t)
            } else if self.buf.is_complete() {
                Some(self.buf.bytes_written())
            } else {
                None
            }
        };
        if let Some(total) = known_total {
            if target_u64 > total {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("seek offset {target_u64} exceeds media length {total}"),
                ));
            }
        }
        self.pos = target_u64;
        let _ = self.file.seek(SeekFrom::Start(self.pos));
        Ok(self.pos)
    }
}

impl MediaSource for ProgressiveReader {
    fn is_seekable(&self) -> bool {
        // Return true only when complete or explicitly opened seekable; returning true while
        // fragmented MP4 is still downloading makes Symphonia's `isomp4` scan to EOF before
        // emitting frame #1 (observed 447-970 ms stall on physical Galaxy A73 Wi-Fi).
        self.seekable || self.buf.is_complete()
    }

    fn byte_len(&self) -> Option<u64> {
        let total = self.buf.total_bytes();
        if total > 0 {
            Some(total)
        } else if self.buf.is_complete() {
            Some(self.buf.bytes_written())
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn progressive_reader_streams_before_completion_and_finalizes_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let part = tmp.path().join("track.part");
        let dest = tmp.path().join("track.m4a");
        let mut writer = File::create(&part).unwrap();
        let cancel = CancelToken::new();
        let pb = ProgressiveBuffer::new(part.clone(), dest.clone(), cancel);
        pb.set_total(10);

        writer.write_all(b"HELLO").unwrap();
        writer.flush().unwrap();
        pb.record_written(5);

        let mut reader = pb.open_reader().unwrap();
        assert!(
            !reader.is_seekable(),
            "incomplete progressive reader must report non-seekable so isomp4 decodes from first sidx/mdat"
        );
        assert!(pb.open_seekable_reader().unwrap().is_seekable());
        let mut first = [0u8; 5];
        reader.read_exact(&mut first).unwrap();
        assert_eq!(&first, b"HELLO");

        let pb_w = pb.clone();
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            writer.write_all(b"WORLD").unwrap();
            writer.flush().unwrap();
            pb_w.record_written(10);
            pb_w.mark_complete();
        });

        let mut second = [0u8; 5];
        reader.read_exact(&mut second).unwrap();
        assert_eq!(&second, b"WORLD");
        assert!(reader.is_seekable());
        assert_eq!(reader.read(&mut [0u8; 4]).unwrap(), 0);
        drop(reader);
        handle.join().unwrap();
        assert!(dest.exists());
        assert_eq!(std::fs::read(&dest).unwrap(), b"HELLOWORLD");
    }

    #[test]
    fn progressive_reader_unblocks_immediately_on_cancel() {
        let tmp = tempfile::tempdir().unwrap();
        let part = tmp.path().join("cancel.part");
        let dest = tmp.path().join("cancel.m4a");
        let _w = File::create(&part).unwrap();
        let cancel = CancelToken::new();
        let pb = ProgressiveBuffer::new(part, dest, cancel.clone());
        let mut reader = pb.open_reader().unwrap();

        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            cancel.cancel();
        });
        let start = std::time::Instant::now();
        let res = reader.read(&mut [0u8; 16]);
        assert!(res.is_err());
        assert!(start.elapsed().as_millis() < 500);
        t.join().unwrap();
    }

    #[test]
    fn progressive_reader_seek_returns_broken_pipe_on_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let part = tmp.path().join("seek_fail.part");
        let dest = tmp.path().join("seek_fail.m4a");
        let _w = File::create(&part).unwrap();
        let pb = ProgressiveBuffer::new(part, dest, CancelToken::new());
        let mut reader = pb.open_reader().unwrap();

        let pb_f = pb.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            pb_f.mark_failed("upstream 500".into());
        });
        let err = reader.seek(SeekFrom::Start(4096)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
        t.join().unwrap();
    }

    #[test]
    fn progressive_reader_does_not_busy_loop_on_short_file() {
        let tmp = tempfile::tempdir().unwrap();
        let part = tmp.path().join("short.part");
        let dest = tmp.path().join("short.m4a");
        let mut w = File::create(&part).unwrap();
        w.write_all(b"AB").unwrap();
        w.flush().unwrap();

        let pb = ProgressiveBuffer::new(part, dest, CancelToken::new());
        // Claim 100 bytes were written even though file only holds 2 bytes.
        pb.record_written(100);
        let mut reader = pb.open_reader().unwrap();

        let mut head = [0u8; 2];
        reader.read_exact(&mut head).unwrap();
        assert_eq!(&head, b"AB");

        let err = reader.read(&mut [0u8; 16]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
    }

    #[test]
    fn mark_complete_rejects_truncated_download() {
        let tmp = tempfile::tempdir().unwrap();
        let part = tmp.path().join("trunc.part");
        let dest = tmp.path().join("trunc.m4a");
        let mut w = File::create(&part).unwrap();
        w.write_all(b"12345").unwrap();
        w.flush().unwrap();
        drop(w);

        let pb = ProgressiveBuffer::new(part, dest.clone(), CancelToken::new());
        pb.set_total(10);
        pb.record_written(5);
        assert!(!pb.mark_complete());
        assert!(!pb.is_complete());
        assert!(pb.is_failed());
        assert!(!dest.exists());
    }

    #[tokio::test]
    async fn set_cancel_swaps_cancelled_token_for_fresh_token() {
        let tmp = tempfile::tempdir().unwrap();
        let part = tmp.path().join("promote.part");
        let dest = tmp.path().join("promote.m4a");
        let mut w = File::create(&part).unwrap();
        w.write_all(b"HELLO").unwrap();
        w.flush().unwrap();

        let old_cancel = CancelToken::new();
        let pb = ProgressiveBuffer::new(part, dest, old_cancel.clone());
        pb.record_written(5);
        old_cancel.cancel();
        assert!(pb.is_cancelled());

        let fresh_cancel = CancelToken::new();
        pb.set_cancel(fresh_cancel.clone());
        assert!(!pb.is_cancelled());
        assert!(pb.wait_for_bytes(5).await.is_ok());

        fresh_cancel.cancel();
        assert!(pb.is_cancelled());
        assert!(pb.wait_for_bytes(10).await.is_err());
    }
}
