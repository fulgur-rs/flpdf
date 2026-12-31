//! Flate compression pipeline stage.
//!
//! qpdf correspondence: Pl_Flate.cc streaming inflate, deflate, warning callback, compression-level, and finish responsibilities.
//! Default inflate
//! uses the pure-Rust `zlib-rs` codec; the qpdf-zlib compatibility feature
//! selects `flate2` backed by classic libz.
//!
//! qpdf's `QPDFJob::setWriterOptions` applies the process-wide compression
//! level before any writer streams are created (`QPDFJob.cc:2847-2851`), so
//! the crate-private setter below intentionally updates the same shared codec
//! state for the canonical writer.

use super::{Pipeline, PipelineError, PipelineRef, PipelineResult};
#[cfg(feature = "qpdf-zlib-compat")]
use flate2::Decompress;
use flate2::{Compress, Compression, FlushCompress, FlushDecompress, Status};
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicI32, Ordering};
#[cfg(test)]
use std::sync::{Mutex, MutexGuard};

pub(crate) const DEFAULT_OUT_BUFFER_SIZE: usize = 65_536;
const Z_BUF_ERROR: i32 = -5;
const BUF_ERROR_WARNING: &str = "input stream is complete but output may still be valid";
static COMPRESSION_LEVEL: AtomicI32 = AtomicI32::new(-1);

fn uninitialized_output_buffer(size: usize) -> Vec<MaybeUninit<u8>> {
    vec![MaybeUninit::uninit(); size]
}

#[cfg(test)]
pub(crate) static COMPRESSION_LEVEL_TEST_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
thread_local! {
    static COMPRESSION_LEVEL_TEST_LOCK_OWNER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(crate) struct CompressionLevelTestGuard {
    _guard: MutexGuard<'static, ()>,
}

#[cfg(test)]
impl Drop for CompressionLevelTestGuard {
    fn drop(&mut self) {
        COMPRESSION_LEVEL_TEST_LOCK_OWNER.with(|owner| owner.set(false));
    }
}

#[cfg(test)]
pub(crate) fn lock_compression_level_for_tests() -> CompressionLevelTestGuard {
    // Check reentrancy before acquiring the mutex: `std::sync::Mutex` is not
    // reentrant, so if the current thread already owns the guard, locking
    // again here would block forever and the assertion below would never
    // run.
    COMPRESSION_LEVEL_TEST_LOCK_OWNER.with(|owner| {
        assert!(
            !owner.replace(true),
            "compression-level test lock is not reentrant"
        );
    });
    let guard = COMPRESSION_LEVEL_TEST_LOCK
        .lock()
        .expect("compression-level test lock is not poisoned");
    CompressionLevelTestGuard { _guard: guard }
}

#[cfg(test)]
fn compression_level_test_lock_owned_by_current_thread() -> bool {
    COMPRESSION_LEVEL_TEST_LOCK_OWNER.with(std::cell::Cell::get)
}

/// The zlib operation performed by [`Flate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlateAction {
    /// Decode a zlib stream.
    Inflate,
    /// Encode a zlib stream.
    Deflate,
}

enum FlateCodec {
    Inflate(InflateCodec),
    Deflate(Compress),
}

// zlib-rs zero-fills its 32 KiB window and builds its whole state on every
// `Inflate::new`, which costs an order of magnitude more than decoding a
// typical page content stream. zlib's own `inflateInit` allocates the window
// lazily, so qpdf, which runs `inflateInit` per `Pl_Flate`
// (`libqpdf/Pl_Flate.cc:97-125`), never pays this. One finished codec per
// thread is therefore kept and `inflateReset` to a fresh raw-deflate state
// (zlib-rs `Inflate::reset`, the same reset `inflateInit` ends with) before
// reuse. The decoded bytes are the codec's either way.
#[cfg(not(feature = "qpdf-zlib-compat"))]
thread_local! {
    static SPARE_INFLATE: std::cell::RefCell<Option<zlib_rs::Inflate>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(not(feature = "qpdf-zlib-compat"))]
fn take_spare_inflate() -> Option<zlib_rs::Inflate> {
    let mut codec = SPARE_INFLATE.with(|spare| spare.borrow_mut().take())?;
    codec.reset(false);
    Some(codec)
}

enum InflateCodec {
    #[cfg(not(feature = "qpdf-zlib-compat"))]
    ZlibRs(zlib_rs::Inflate),
    #[cfg(feature = "qpdf-zlib-compat")]
    Flate2(Decompress),
}

impl InflateCodec {
    fn new() -> Self {
        #[cfg(feature = "qpdf-zlib-compat")]
        {
            Self::Flate2(Decompress::new(false))
        }
        #[cfg(not(feature = "qpdf-zlib-compat"))]
        {
            Self::ZlibRs(take_spare_inflate().unwrap_or_else(|| zlib_rs::Inflate::new(false, 15)))
        }
    }

    /// Keep a codec whose stream finished cleanly for the next inflate on
    /// this thread.
    fn recycle(self) {
        match self {
            #[cfg(not(feature = "qpdf-zlib-compat"))]
            Self::ZlibRs(codec) => SPARE_INFLATE.with(|spare| *spare.borrow_mut() = Some(codec)),
            #[cfg(feature = "qpdf-zlib-compat")]
            Self::Flate2(_) => {}
        }
    }

    fn total_in(&self) -> u64 {
        match self {
            #[cfg(not(feature = "qpdf-zlib-compat"))]
            Self::ZlibRs(codec) => codec.total_in(),
            #[cfg(feature = "qpdf-zlib-compat")]
            Self::Flate2(codec) => codec.total_in(),
        }
    }

    fn total_out(&self) -> u64 {
        match self {
            #[cfg(not(feature = "qpdf-zlib-compat"))]
            Self::ZlibRs(codec) => codec.total_out(),
            #[cfg(feature = "qpdf-zlib-compat")]
            Self::Flate2(codec) => codec.total_out(),
        }
    }

    fn decompress_uninit(
        &mut self,
        input: &[u8],
        output: &mut [MaybeUninit<u8>],
        flush: FlushDecompress,
    ) -> std::result::Result<Status, String> {
        match self {
            #[cfg(not(feature = "qpdf-zlib-compat"))]
            Self::ZlibRs(codec) => {
                let flush = match flush {
                    FlushDecompress::None => zlib_rs::InflateFlush::NoFlush,
                    FlushDecompress::Sync => zlib_rs::InflateFlush::SyncFlush,
                    FlushDecompress::Finish => zlib_rs::InflateFlush::Finish,
                    _ => zlib_rs::InflateFlush::NoFlush,
                };
                // qpdf surfaces zlib's detailed `strm.msg` ("invalid code lengths
                // set"), not the generic return-code name, so prefer the codec's
                // message exactly as the qpdf-zlib branch below does.
                match codec.decompress_uninit(input, output, flush) {
                    Ok(status) => Ok(match status {
                        zlib_rs::Status::Ok => Status::Ok,
                        zlib_rs::Status::BufError => Status::BufError,
                        zlib_rs::Status::StreamEnd => Status::StreamEnd,
                    }),
                    Err(error) => Err(codec
                        .error_message()
                        .unwrap_or_else(|| error.as_str())
                        .to_owned()),
                }
            }
            #[cfg(feature = "qpdf-zlib-compat")]
            Self::Flate2(codec) => codec
                .decompress_uninit(input, output, flush)
                .map_err(|error| {
                    error
                        .message()
                        .unwrap_or("zlib decompression error")
                        .to_owned()
                }),
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum InflatePhase {
    Header,
    DictId,
    Body,
    Trailer,
    Ended,
}

struct InflateState {
    phase: InflatePhase,
    header: [u8; 2],
    header_len: usize,
    dictid_len: usize,
    trailer: [u8; 4],
    trailer_len: usize,
}

impl InflateState {
    fn new() -> Self {
        Self {
            phase: InflatePhase::Header,
            header: [0; 2],
            header_len: 0,
            dictid_len: 0,
            trailer: [0; 4],
            trailer_len: 0,
        }
    }
}

type WarnCallback<'a> = dyn FnMut(&str, i32) -> PipelineResult<()> + 'a;

pub(crate) struct FlateStage<'a> {
    identifier: String,
    next: PipelineRef<'a>,
    action: FlateAction,
    compression_level: Option<i32>,
    codec: Option<FlateCodec>,
    inflate_state: InflateState,
    finished: bool,
    /// qpdf allocates one reusable output buffer in `Pl_Flate::Members`. The
    /// deflater uses initialized storage so flate2's safe `compress` path does
    /// not repeat miniz's `compress_uninit` zero-fill on every small write;
    /// inflate keeps the uninitialized storage needed by the direct zlib-rs
    /// decoder and avoids touching 65,536 bytes for every short-lived stage.
    output: Vec<MaybeUninit<u8>>,
    deflate_output: Vec<u8>,
    /// qpdf `Pl_Flate::Members::written`: inflated bytes counted against
    /// `flate_max_memory` while that limit is set.
    written: u64,
    warn_callback: Option<Box<WarnCallback<'a>>>,
}

impl<'a> FlateStage<'a> {
    pub(crate) fn new(
        identifier: impl Into<String>,
        next: impl Into<PipelineRef<'a>>,
        action: FlateAction,
        out_buffer_size: usize,
    ) -> PipelineResult<Self> {
        Self::new_with_compression_level(identifier, next, action, out_buffer_size, None)
    }

    fn new_with_compression_level(
        identifier: impl Into<String>,
        next: impl Into<PipelineRef<'a>>,
        action: FlateAction,
        out_buffer_size: usize,
        compression_level: Option<i32>,
    ) -> PipelineResult<Self> {
        let identifier = identifier.into();
        if out_buffer_size == 0 {
            return Err(PipelineError::runtime(
                "Pl_Flate: output buffer size must be greater than zero",
            ));
        }
        if out_buffer_size > u32::MAX as usize {
            return Err(PipelineError::runtime(
                "Pl_Flate: zlib doesn't support buffer sizes larger than unsigned int",
            ));
        }

        let (output, deflate_output) = match action {
            FlateAction::Inflate => (uninitialized_output_buffer(out_buffer_size), Vec::new()),
            FlateAction::Deflate => (Vec::new(), vec![0; out_buffer_size]),
        };

        Ok(Self {
            identifier,
            next: next.into(),
            action,
            compression_level,
            codec: None,
            inflate_state: InflateState::new(),
            finished: false,
            output,
            deflate_output,
            written: 0,
            warn_callback: None,
        })
    }

    pub(crate) fn set_compression_level(level: i32) -> PipelineResult<()> {
        // qpdf's Pl_Flate::setCompressionLevel only stores the value
        // (`libqpdf/Pl_Flate.cc:221-224`). zlib validates it lazily at
        // deflateInit time, where the owning stream's retry boundary can
        // report the failure and fall back to unfiltered bytes.
        #[cfg(test)]
        let _test_guard = (!compression_level_test_lock_owned_by_current_thread())
            .then(|| COMPRESSION_LEVEL_TEST_LOCK.lock().unwrap());
        COMPRESSION_LEVEL.store(level, Ordering::Relaxed);
        Ok(())
    }

    pub(crate) fn set_warn_callback(
        &mut self,
        callback: impl FnMut(&str, i32) -> PipelineResult<()> + 'a,
    ) {
        self.warn_callback = Some(Box::new(callback));
    }

    fn warn(&mut self, message: &str, code: i32) -> PipelineResult<()> {
        let Some(callback) = self.warn_callback.as_mut() else {
            return Ok(());
        };
        callback(message, code)
    }

    fn handle_buf_error(&mut self, status: Status) -> PipelineResult<bool> {
        if status != Status::BufError {
            return Ok(false);
        }
        self.warn(BUF_ERROR_WARNING, Z_BUF_ERROR)?;
        Ok(true)
    }

    fn initialize_codec(&mut self) -> PipelineResult<()> {
        if self.codec.is_some() {
            return Ok(());
        }
        #[cfg(test)]
        let _test_guard = if self.action == FlateAction::Deflate
            && self.compression_level.is_none()
            && !compression_level_test_lock_owned_by_current_thread()
        {
            Some(COMPRESSION_LEVEL_TEST_LOCK.lock().unwrap())
        } else {
            None
        };
        self.codec = Some(match self.action {
            FlateAction::Inflate => FlateCodec::Inflate(InflateCodec::new()),
            FlateAction::Deflate => {
                let level = self
                    .compression_level
                    .unwrap_or_else(|| COMPRESSION_LEVEL.load(Ordering::Relaxed));
                let compression = match level {
                    -1 => Compression::default(),
                    0..=9 => Compression::new(level as u32),
                    _ => {
                        return Err(PipelineError::runtime(format!(
                            "{}: deflate: Init: zlib stream error",
                            self.identifier
                        )))
                    }
                };
                FlateCodec::Deflate(Compress::new(compression, true))
            }
        });
        Ok(())
    }

    fn zlib_format_error(&self, detail: &'static str) -> PipelineError {
        PipelineError::runtime(format!("{}: inflate: data: {detail}", self.identifier))
    }

    fn consume_zlib_header(&mut self, data: &[u8]) -> PipelineResult<usize> {
        let state = &mut self.inflate_state;
        let consumed = (2 - state.header_len).min(data.len());
        state.header[state.header_len..state.header_len + consumed]
            .copy_from_slice(&data[..consumed]);
        state.header_len += consumed;
        if state.header_len != 2 {
            return Ok(consumed);
        }

        let [cmf, flg] = state.header;
        if ((u16::from(cmf) << 8) | u16::from(flg)) % 31 != 0 {
            return Err(self.zlib_format_error("incorrect header check"));
        }
        if cmf & 0x0f != 8 {
            return Err(self.zlib_format_error("unknown compression method"));
        }
        if cmf >> 4 > 7 {
            return Err(self.zlib_format_error("invalid window size"));
        }
        self.inflate_state.phase = if flg & 0x20 != 0 {
            InflatePhase::DictId
        } else {
            InflatePhase::Body
        };
        Ok(consumed)
    }

    fn consume_zlib_dictid(&mut self, data: &[u8]) -> PipelineResult<usize> {
        let remaining = 4 - self.inflate_state.dictid_len;
        let consumed = remaining.min(data.len());
        self.inflate_state.dictid_len += consumed;
        if self.inflate_state.dictid_len == 4 {
            return Err(self.zlib_format_error("zlib unknown error (2)"));
        }
        Ok(consumed)
    }

    fn consume_zlib_trailer(&mut self, data: &[u8]) {
        let state = &mut self.inflate_state;
        let consumed = (4 - state.trailer_len).min(data.len());
        state.trailer[state.trailer_len..state.trailer_len + consumed]
            .copy_from_slice(&data[..consumed]);
        state.trailer_len += consumed;
        if state.trailer_len == 4 {
            // qpdf intentionally accepts the checksum-only mismatch represented
            // by zlib's exact "incorrect data check" diagnostic.
            state.phase = InflatePhase::Ended;
        }
    }

    fn write_deflate(
        &mut self,
        codec: &mut Compress,
        data: &[u8],
        flush: FlushCompress,
    ) -> PipelineResult<()> {
        let mut input_offset = 0;

        loop {
            let before_in = codec.total_in();
            let before_out = codec.total_out();
            let result = codec.compress(&data[input_offset..], &mut self.deflate_output, flush);
            let consumed = (codec.total_in() - before_in) as usize;
            let produced = (codec.total_out() - before_out) as usize;
            input_offset += consumed;
            let identifier = &self.identifier;
            let detail = "deflate: data: zlib compression error";
            let status =
                result.map_err(|_| PipelineError::runtime(format!("{identifier}: {detail}")))?;

            if produced > 0 {
                let output = &self.deflate_output[..produced];
                self.next.write(output)?;
            }

            if status == Status::StreamEnd || self.handle_buf_error(status)? {
                return Ok(());
            }
            if flush != FlushCompress::Finish
                && input_offset == data.len()
                && produced < self.deflate_output.len()
            {
                return Ok(());
            }
        }
    }

    fn write_inflate(
        &mut self,
        codec: &mut InflateCodec,
        data: &[u8],
        flush: FlushDecompress,
    ) -> PipelineResult<()> {
        let mut input_offset = 0;

        loop {
            match self.inflate_state.phase {
                InflatePhase::Header => {
                    input_offset += self.consume_zlib_header(&data[input_offset..])?;
                    if matches!(self.inflate_state.phase, InflatePhase::Header) {
                        if flush == FlushDecompress::Finish {
                            self.warn(BUF_ERROR_WARNING, Z_BUF_ERROR)?;
                        }
                        return Ok(());
                    }
                    if input_offset == data.len() && flush != FlushDecompress::Finish {
                        return Ok(());
                    }
                    if matches!(self.inflate_state.phase, InflatePhase::DictId) {
                        continue;
                    }
                }
                InflatePhase::DictId => {
                    self.consume_zlib_dictid(&data[input_offset..])?;
                    if flush == FlushDecompress::Finish {
                        self.warn(BUF_ERROR_WARNING, Z_BUF_ERROR)?;
                    }
                    return Ok(());
                }
                InflatePhase::Trailer => {
                    self.consume_zlib_trailer(&data[input_offset..]);
                    if matches!(self.inflate_state.phase, InflatePhase::Trailer)
                        && flush == FlushDecompress::Finish
                    {
                        self.warn(BUF_ERROR_WARNING, Z_BUF_ERROR)?;
                    }
                    return Ok(());
                }
                InflatePhase::Ended => return Ok(()),
                InflatePhase::Body => {}
            }

            let before_in = codec.total_in();
            let before_out = codec.total_out();
            let result = codec.decompress_uninit(&data[input_offset..], &mut self.output, flush);
            let consumed = (codec.total_in() - before_in) as usize;
            let produced = (codec.total_out() - before_out) as usize;
            input_offset += consumed;
            let status = match result {
                Ok(status) => status,
                Err(source) => {
                    let detail = source;
                    return Err(PipelineError::runtime(format!(
                        "{}: inflate: data: {detail}",
                        self.identifier
                    )));
                }
            };

            if self.handle_buf_error(status)? {
                return Ok(());
            }

            if produced > 0 {
                // qpdf `Pl_Flate::handleData` (`Pl_Flate.cc:201-207`).
                let memory_limit = crate::global::Limits::flate_max_memory();
                if memory_limit > 0 {
                    self.written += produced as u64;
                    if self.written > memory_limit {
                        return Err(PipelineError::runtime("PL_Flate memory limit exceeded"));
                    }
                }
                let output = Self::initialized_output_slice(&self.output, produced);
                self.next.write(output)?;
            }

            if status == Status::StreamEnd {
                self.inflate_state.phase = InflatePhase::Trailer;
                continue;
            }
            if input_offset == data.len() && produced < self.output.len() {
                return Ok(());
            }
        }
    }

    /// View the first `length` bytes of `buffer` as initialized.
    ///
    /// The returned lifetime is elided from `buffer`, so the borrow checker
    /// keeps the view from outliving the storage it points into, and `length`
    /// is bounded by the slice's own length rather than by a `debug_assert!`
    /// that a release build compiles out.
    #[allow(unsafe_code)]
    fn initialized_output_slice(buffer: &[MaybeUninit<u8>], length: usize) -> &[u8] {
        let initialized = &buffer[..length];
        // SAFETY: `flate2`/zlib-rs `*_uninit` reports only bytes written to the
        // supplied output slice. Every byte in this range is initialized
        // before this view is created, and the slicing above rejects a
        // `length` past the end of the buffer instead of reading out of bounds.
        unsafe { std::slice::from_raw_parts(initialized.as_ptr().cast::<u8>(), length) }
    }

    fn process_codec(&mut self, data: &[u8], finishing: bool) -> PipelineResult<()> {
        let Some(mut codec) = self.codec.take() else {
            return Ok(());
        };
        let result = match &mut codec {
            FlateCodec::Inflate(codec) => self.write_inflate(
                codec,
                data,
                if finishing {
                    FlushDecompress::Finish
                } else {
                    FlushDecompress::Sync
                },
            ),
            FlateCodec::Deflate(codec) => self.write_deflate(
                codec,
                data,
                if finishing {
                    FlushCompress::Finish
                } else {
                    FlushCompress::None
                },
            ),
        };
        self.codec = Some(codec);
        result
    }

    fn finish_codec(&mut self) -> PipelineResult<()> {
        self.process_codec(&[], true)
    }
}

impl Pipeline for FlateStage<'_> {
    fn identifier(&self) -> &str {
        &self.identifier
    }

    fn write(&mut self, data: &[u8]) -> PipelineResult<()> {
        if self.finished {
            return Err(PipelineError::logic(format!(
                "{}: Pl_Flate: write() called after finish() called",
                self.identifier
            )));
        }
        if data.is_empty() {
            return Ok(());
        }

        self.initialize_codec()?;
        self.process_codec(data, false)
    }

    fn write_up_predictor_row(
        &mut self,
        row: &[u8],
        previous: Option<&[u8]>,
    ) -> PipelineResult<()> {
        if self.finished {
            return Err(PipelineError::logic(format!(
                "{}: Pl_Flate: write() called after finish() called",
                self.identifier
            )));
        }
        if self.action != FlateAction::Deflate {
            self.write(&[2])?;
            if let Some(previous) = previous {
                for (&current, &previous) in row.iter().zip(previous) {
                    self.write(&[current.wrapping_sub(previous)])?;
                }
            } else {
                self.write(row)?;
            }
            return Ok(());
        }
        self.initialize_codec()?;
        let Some(FlateCodec::Deflate(mut codec)) = self.codec.take() else {
            unreachable!("codec invariant") // cov:ignore: action guarantees the Deflate codec variant
        };
        let result = (|| {
            // Keep the same one-byte codec input sequence as the default
            // Pipeline implementation. The optimization is only that the
            // Flate stage retains its codec across the row instead of taking
            // it out of the stage for every qpdf-sized write callback.
            self.write_deflate(&mut codec, &[2], FlushCompress::None)?;
            if let Some(previous) = previous {
                for (&current, &previous) in row.iter().zip(previous) {
                    let encoded = [current.wrapping_sub(previous)];
                    self.write_deflate(&mut codec, &encoded, FlushCompress::None)?;
                }
            } else {
                self.write_deflate(&mut codec, row, FlushCompress::None)?;
            }
            Ok(())
        })();
        self.codec = Some(FlateCodec::Deflate(codec));
        result
    }

    fn finish(&mut self) -> PipelineResult<()> {
        if self.finished {
            return self.next.finish();
        }
        // qpdf `Pl_Flate::finish` (`Pl_Flate.cc:224-226`) compares without
        // checking that a limit is set; `written` only grows while one is.
        if self.written > crate::global::Limits::flate_max_memory() {
            return Err(PipelineError::runtime("PL_Flate memory limit exceeded"));
        }

        match self.finish_codec() {
            Ok(()) => {
                self.finished = true;
                if let Some(FlateCodec::Inflate(codec)) = self.codec.take() {
                    codec.recycle();
                }
                self.next.finish()
            }
            Err(first) => {
                let _ = self.next.finish();
                Err(PipelineError::runtime(first.to_string()))
            }
        }
    }
}

/// Public qpdf-shaped `Pl_Flate` pipeline.
///
/// qpdf exposes `Pl_Flate` to standalone tools such as `zlib-flate`, while
/// the writer's internal pipeline also needs the same codec. This wrapper
/// exposes only the public qpdf consumer boundary and keeps the ownership
/// adapter (`PipelineRef`) private to the crate.
#[doc(alias = "Pl_Flate")]
pub struct Flate<'a> {
    inner: FlateStage<'a>,
}

impl<'a> Flate<'a> {
    /// Construct a zlib pipeline with qpdf's default 65,536-byte output buffer.
    pub fn new(
        identifier: impl Into<String>,
        next: &'a mut dyn Pipeline,
        action: FlateAction,
    ) -> PipelineResult<Self> {
        Self::new_with_buffer_size(identifier, next, action, DEFAULT_OUT_BUFFER_SIZE)
    }

    /// Construct a zlib pipeline with an explicit output buffer size.
    pub fn new_with_buffer_size(
        identifier: impl Into<String>,
        next: &'a mut dyn Pipeline,
        action: FlateAction,
        out_buffer_size: usize,
    ) -> PipelineResult<Self> {
        Ok(Self {
            inner: FlateStage::new(identifier, next, action, out_buffer_size)?,
        })
    }

    /// Construct a zlib pipeline with an explicit qpdf compression level.
    ///
    /// The level is validated lazily on the first non-empty deflate write,
    /// matching qpdf's `Pl_Flate::setCompressionLevel` followed by zlib's
    /// `deflateInit` timing. `-1` selects zlib's default level.
    pub fn new_with_compression_level(
        identifier: impl Into<String>,
        next: &'a mut dyn Pipeline,
        action: FlateAction,
        compression_level: i32,
    ) -> PipelineResult<Self> {
        Ok(Self {
            inner: FlateStage::new_with_compression_level(
                identifier,
                next,
                action,
                DEFAULT_OUT_BUFFER_SIZE,
                Some(compression_level),
            )?, // cov:ignore: the public constructor always uses its fixed valid default buffer size
        })
    }

    /// Set qpdf's process-wide deflate compression level.
    pub fn set_compression_level(level: i32) -> PipelineResult<()> {
        FlateStage::set_compression_level(level)
    }

    /// Return whether zopfli compression is compiled in.
    ///
    /// Always `false`: this crate has no zopfli encoder, so it behaves like
    /// qpdf built without zopfli (`Pl_Flate.cc:336-344`).
    #[must_use]
    pub fn zopfli_supported() -> bool {
        false
    }

    /// Return whether zopfli compression is in use.
    ///
    /// Always `false`, because [`Self::zopfli_supported`] is `false`
    /// (`Pl_Flate.cc:346-356`).
    #[must_use]
    pub fn zopfli_enabled() -> bool {
        Self::zopfli_supported()
    }

    /// Check the `QPDF_ZOPFLI` environment variable against the missing
    /// zopfli support.
    ///
    /// Returns `true` when the variable is unset, `disabled` or `silent`.
    /// Any other value except `force` writes two warning lines to `logger`
    /// (the default logger when `None`) and returns `false`.
    ///
    /// # Errors
    /// Returns [`crate::Error::System`] when `QPDF_ZOPFLI` is `force`, and
    /// any error from writing the warning.
    pub fn zopfli_check_env(logger: Option<&crate::Logger>) -> crate::Result<bool> {
        Self::zopfli_check_value(std::env::var_os("QPDF_ZOPFLI").as_deref(), logger)
    }

    fn zopfli_check_value(
        value: Option<&std::ffi::OsStr>,
        logger: Option<&crate::Logger>,
    ) -> crate::Result<bool> {
        if Self::zopfli_supported() {
            return Ok(true); // cov:ignore: this crate is built without zopfli
        }
        let Some(value) = value else {
            return Ok(true);
        };
        if value == "disabled" || value == "silent" {
            return Ok(true);
        }
        if value == "force" {
            return Err(crate::Error::System(
                "QPDF_ZOPFLI=force, and zopfli support is not enabled".to_owned(),
            ));
        }
        let default_logger;
        let logger = match logger {
            Some(logger) => logger,
            None => {
                default_logger = crate::Logger::default_logger();
                &default_logger
            }
        };
        logger.warn("QPDF_ZOPFLI is set, but libqpdf was not built with zopfli support\n")?;
        logger.warn(
            "Set QPDF_ZOPFLI=silent to suppress this warning and use zopfli when available.\n",
        )?;
        Ok(false)
    }

    /// Install qpdf's warning callback for inflate `Z_BUF_ERROR` conditions.
    pub fn set_warn_callback(
        &mut self,
        callback: impl FnMut(&str, i32) -> PipelineResult<()> + 'a,
    ) {
        self.inner.set_warn_callback(callback);
    }
}

impl Pipeline for Flate<'_> {
    fn identifier(&self) -> &str {
        self.inner.identifier()
    }

    fn write(&mut self, data: &[u8]) -> PipelineResult<()> {
        self.inner.write(data)
    }

    fn finish(&mut self) -> PipelineResult<()> {
        self.inner.finish()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn zopfli_is_never_supported_and_the_environment_is_checked_like_qpdf() {
        assert!(!Flate::zopfli_supported());
        assert!(!Flate::zopfli_enabled());
        for value in [None, Some("disabled"), Some("silent")] {
            assert!(
                Flate::zopfli_check_value(value.map(std::ffi::OsStr::new), None).unwrap(),
                "{value:?}"
            );
        }
        let error =
            Flate::zopfli_check_value(Some(std::ffi::OsStr::new("force")), None).unwrap_err();
        assert!(
            matches!(&error, crate::Error::System(message)
                if message == "QPDF_ZOPFLI=force, and zopfli support is not enabled"),
            "{error:?}"
        );
    }

    use super::{
        lock_compression_level_for_tests, Flate, FlateAction, FlateStage, BUF_ERROR_WARNING,
        Z_BUF_ERROR,
    };
    #[cfg(not(feature = "qpdf-zlib-compat"))]
    use super::{FlateCodec, InflateCodec};
    use crate::pipeline::buffer::Buffer;
    use crate::pipeline::{Pipeline, PipelineError, PipelineResult};
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    #[cfg(not(feature = "qpdf-zlib-compat"))]
    #[test]
    fn default_inflate_route_uses_the_direct_zlib_rs_codec() {
        let encoded = deflate_chunks(&[b"backend"], 64).expect("encode probe input");
        let mut sink = Buffer::new("sink", None);
        {
            let mut flate = FlateStage::new("flate", &mut sink, FlateAction::Inflate, 64)
                .expect("inflate stage");
            flate.write(&encoded).expect("inflate probe input");

            assert!(matches!(
                flate.codec,
                Some(FlateCodec::Inflate(InflateCodec::ZlibRs(_)))
            ));
            flate.finish().expect("finish inflate probe");
        }
        assert_eq!(sink.get_buffer().expect("decoded probe output"), b"backend");
    }

    fn inflate_all(encoded: &[u8]) -> PipelineResult<Vec<u8>> {
        let mut sink = Buffer::new("sink", None);
        {
            let mut flate = FlateStage::new("flate", &mut sink, FlateAction::Inflate, 64)?;
            flate.write(encoded)?;
            flate.finish()?;
        }
        sink.get_buffer()
    }

    #[test]
    fn inflate_enforces_the_flate_memory_limit_like_qpdf() {
        // Unit-test state is per thread.
        let encoded = deflate_chunks(&[&[b'x'; 100]], 64).expect("encode");
        crate::global::Limits::set_flate_max_memory(100);
        assert_eq!(
            inflate_all(&encoded).expect("100 bytes fit"),
            vec![b'x'; 100]
        );
        crate::global::Limits::set_flate_max_memory(99);
        assert_eq!(
            inflate_all(&encoded).unwrap_err().to_string(),
            "PL_Flate memory limit exceeded"
        );

        // finish repeats the check after a write that exceeded the limit.
        let mut sink = Buffer::new("sink", None);
        let mut flate = FlateStage::new("flate", &mut sink, FlateAction::Inflate, 64).unwrap();
        assert!(flate.write(&encoded).is_err());
        assert_eq!(
            flate.finish().unwrap_err().to_string(),
            "PL_Flate memory limit exceeded"
        );
        crate::global::Limits::set_flate_max_memory(0);
    }

    #[cfg(not(feature = "qpdf-zlib-compat"))]
    #[test]
    fn a_finished_inflate_codec_is_reset_and_reused_for_the_next_stream() {
        let first = deflate_chunks(&[b"first stream"], 64).expect("encode first");
        let second = deflate_chunks(&[b"second, longer stream"], 64).expect("encode second");
        super::SPARE_INFLATE.with(|spare| *spare.borrow_mut() = None);

        assert_eq!(inflate_all(&first).expect("decode first"), b"first stream");
        assert!(
            super::SPARE_INFLATE.with(|spare| spare.borrow().is_some()),
            "a cleanly finished stream leaves its codec for reuse"
        );
        assert_eq!(
            inflate_all(&second).expect("decode second with the reused codec"),
            b"second, longer stream"
        );
    }

    #[test]
    fn a_failed_inflate_does_not_affect_the_next_stream() {
        let good = deflate_chunks(&[b"after the failure"], 64).expect("encode");
        // A zlib header followed by an invalid block type.
        let bad = [0x78, 0x9c, 0xff, 0xff, 0xff, 0xff];
        assert!(inflate_all(&bad).is_err());
        assert_eq!(
            inflate_all(&good).expect("decode after a failed stream"),
            b"after the failure"
        );
        assert_eq!(
            inflate_all(&good).expect("decode again"),
            b"after the failure"
        );
    }

    fn deflate_chunks(chunks: &[&[u8]], out_buffer_size: usize) -> PipelineResult<Vec<u8>> {
        let _guard = lock_compression_level_for_tests();
        FlateStage::set_compression_level(-1)?;
        let mut sink = Buffer::new("sink", None);
        {
            let mut flate =
                FlateStage::new("flate", &mut sink, FlateAction::Deflate, out_buffer_size)?;
            for chunk in chunks {
                flate.write(chunk)?;
            }
            flate.finish()?;
        }
        sink.get_buffer()
    }

    fn inflate_chunks<'b>(
        chunks: impl IntoIterator<Item = &'b [u8]>,
        out_buffer_size: usize,
    ) -> PipelineResult<Vec<u8>> {
        let mut sink = Buffer::new("sink", None);
        {
            let mut flate =
                FlateStage::new("flate", &mut sink, FlateAction::Inflate, out_buffer_size)?;
            for chunk in chunks {
                flate.write(chunk)?;
            }
            flate.finish()?;
        }
        sink.get_buffer()
    }

    fn small_window_distance_vector() -> Vec<u8> {
        let mut encoded = vec![0x08, 0x1d, 0x73];
        encoded.extend(std::iter::repeat_n(0x74, 256));
        encoded.extend_from_slice(&[0x04, 0x06, 0x00, 0x00, 0xa9, 0xfd, 0x42, 0x05]);
        encoded
    }

    fn valid_prefix_then_invalid_stored_block() -> (Vec<u8>, Vec<u8>) {
        let mut encoded = vec![
            0x78, 0x01, // zlib header
            0x00, 0xff, 0xff, 0x00, 0x00, // non-final stored block, 65,535 bytes
        ];
        encoded.extend(std::iter::repeat_n(b'A', 65_535));
        encoded.extend_from_slice(&[
            0x00, 0x02, 0x00, 0xfd, 0xff, b'B', b'C', // valid non-final two-byte block
            0x01, 0x01, 0x00, 0x00, 0x00, // final block with invalid LEN/NLEN
        ]);

        let mut decoded = vec![b'A'; 65_535];
        decoded.extend_from_slice(b"BC");
        (encoded, decoded)
    }

    fn deflate_after_level_change(
        input: &[u8],
        level_at_new: i32,
        level_at_first_write: i32,
    ) -> Vec<u8> {
        FlateStage::set_compression_level(level_at_new).unwrap();
        let mut sink = Buffer::new("sink", None);
        {
            let mut flate = FlateStage::new("flate", &mut sink, FlateAction::Deflate, 17).unwrap();
            FlateStage::set_compression_level(level_at_first_write).unwrap();
            flate.write(input).unwrap();
            flate.finish().unwrap();
        }
        sink.get_buffer().unwrap()
    }

    #[test]
    fn up_predictor_row_keeps_qpdf_byte_chunking_and_deflate_output() {
        let _guard = lock_compression_level_for_tests();
        FlateStage::set_compression_level(-1).unwrap();
        let row = [1, 2, 3, 4];
        let previous = [0, 1, 1, 0];

        let mut expected_sink = RecordingSink::default();
        {
            let mut expected =
                FlateStage::new("expected", &mut expected_sink, FlateAction::Deflate, 65_536)
                    .unwrap();
            for byte in [[2], [1], [1], [2], [4]] {
                expected.write(&byte).unwrap();
            }
            expected.finish().unwrap();
        }

        let mut actual_sink = RecordingSink::default();
        {
            let mut actual =
                FlateStage::new("actual", &mut actual_sink, FlateAction::Deflate, 65_536).unwrap();
            actual
                .write_up_predictor_row(&row, Some(&previous))
                .unwrap();
            actual.finish().unwrap();
        }

        assert_eq!(actual_sink.chunks, expected_sink.chunks);
    }

    #[test]
    fn predictor_row_hook_keeps_inflate_fallback_and_terminal_error_shape() {
        let mut sink = RecordingSink::default();
        let mut inflate = FlateStage::new("inflate", &mut sink, FlateAction::Inflate, 64).unwrap();
        assert!(inflate.write_up_predictor_row(&[0], Some(&[0])).is_err());

        let mut sink = RecordingSink::default();
        let mut inflate = FlateStage::new("inflate", &mut sink, FlateAction::Inflate, 64).unwrap();
        inflate
            .write_up_predictor_row(&[], None)
            .expect("an incomplete header is deferred until finish");

        let mut sink = RecordingSink::default();
        let mut deflate = FlateStage::new("deflate", &mut sink, FlateAction::Deflate, 64).unwrap();
        deflate
            .finish()
            .expect("an unused deflate stage can finish before any write");
        let error = deflate
            .write_up_predictor_row(&[1], None)
            .expect_err("predictor writes after finish use qpdf's logic error");
        assert!(error
            .to_string()
            .contains("write() called after finish() called"));

        let mut sink = RecordingSink::default();
        let mut deflate = FlateStage::new("deflate", &mut sink, FlateAction::Deflate, 64).unwrap();
        deflate
            .write_up_predictor_row(&[1], None)
            .expect("a first predictor row uses the direct row path");
        deflate.finish().unwrap();
    }

    #[derive(Default)]
    struct RecordingSink {
        chunks: Vec<Vec<u8>>,
        finishes: usize,
    }

    impl Pipeline for RecordingSink {
        fn identifier(&self) -> &str {
            "recording"
        }

        fn write(&mut self, data: &[u8]) -> PipelineResult<()> {
            self.chunks.push(data.to_vec());
            Ok(())
        }

        fn finish(&mut self) -> PipelineResult<()> {
            self.finishes += 1;
            Ok(())
        }
    }

    #[derive(Default)]
    struct FinishFaultSink {
        finishes: usize,
    }

    impl Pipeline for FinishFaultSink {
        fn identifier(&self) -> &str {
            "finish-fault"
        }

        fn write(&mut self, _data: &[u8]) -> PipelineResult<()> {
            Ok(())
        }

        fn finish(&mut self) -> PipelineResult<()> {
            self.finishes += 1;
            Err(PipelineError::logic(format!(
                "{}: finish failed",
                self.identifier()
            )))
        }
    }

    struct ArmedWriteFaultSink {
        armed: Rc<Cell<bool>>,
        finishes: usize,
    }

    impl Pipeline for ArmedWriteFaultSink {
        fn identifier(&self) -> &str {
            "armed-write-fault"
        }

        fn write(&mut self, _data: &[u8]) -> PipelineResult<()> {
            if self.armed.get() {
                return Err(PipelineError::logic(format!(
                    "{}: write failed",
                    self.identifier()
                )));
            }
            Ok(())
        }

        fn finish(&mut self) -> PipelineResult<()> {
            self.finishes += 1;
            Ok(())
        }
    }

    #[test]
    fn deflate_is_invariant_to_input_chunking_and_finishes_zlib_stream() {
        let input = b"abcabcabcabcabcabc";
        let one = deflate_chunks(&[input.as_slice()], 65_536).unwrap();
        let many = deflate_chunks(&[b"a", b"bcabc", b"abcabcabcabc"], 3).unwrap();
        assert_eq!(one, many);

        let mut decoder = flate2::read::ZlibDecoder::new(one.as_slice());
        let mut decoded = Vec::new();
        std::io::Read::read_to_end(&mut decoder, &mut decoded).unwrap();
        assert_eq!(decoded, input);
    }

    #[test]
    fn write_after_finish_matches_qpdf_logic_error() {
        let mut sink = Buffer::new("sink", None);
        let mut flate = FlateStage::new("flate", &mut sink, FlateAction::Deflate, 8).unwrap();
        flate.finish().unwrap();
        let err = flate.write(b"x").unwrap_err();
        assert_eq!(
            err.to_string(),
            "flate: Pl_Flate: write() called after finish() called"
        );
    }

    #[test]
    fn inflate_is_invariant_to_input_and_output_boundaries() {
        let encoded = deflate_chunks(&[b"payload payload payload"], 7).unwrap();
        let decoded = inflate_chunks(encoded.chunks(2), 3).unwrap();
        assert_eq!(decoded, b"payload payload payload");
    }

    #[test]
    fn lock_compression_level_for_tests_panics_instead_of_deadlocking_on_reentry() {
        let _outer = lock_compression_level_for_tests();
        // A reentrant call on the same thread must hit the ownership
        // assertion before ever attempting to lock the (non-reentrant)
        // mutex; if the checks were ordered the other way around, this call
        // would hang forever instead of unwinding.
        let reentrant = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
            lock_compression_level_for_tests,
        ));
        assert!(
            reentrant.is_err(),
            "a reentrant lock attempt must panic, not deadlock"
        );
    }

    #[test]
    fn compression_level_setter_accepts_qpdf_zlib_values() {
        let _guard = lock_compression_level_for_tests();
        FlateStage::set_compression_level(-1).unwrap();
        FlateStage::set_compression_level(0).unwrap();
        FlateStage::set_compression_level(1).unwrap();
        FlateStage::set_compression_level(9).unwrap();
        assert!(FlateStage::set_compression_level(-2).is_ok());
        assert!(FlateStage::set_compression_level(10).is_ok());
        FlateStage::set_compression_level(-1).unwrap();
    }

    #[test]
    fn invalid_deflate_level_fails_at_first_nonempty_write_like_qpdf() {
        let _guard = lock_compression_level_for_tests();
        let mut sink = Buffer::new("sink", None);
        let mut flate = FlateStage::new_with_compression_level(
            "flate",
            &mut sink,
            FlateAction::Deflate,
            8,
            Some(10),
        )
        .unwrap();
        let error = flate.write(b"payload").unwrap_err();
        assert_eq!(error.message(), "flate: deflate: Init: zlib stream error");
    }

    #[test]
    fn invalid_deflate_level_is_not_initialized_for_empty_input() {
        let _guard = lock_compression_level_for_tests();
        let mut sink = Buffer::new("sink", None);
        let mut flate = FlateStage::new_with_compression_level(
            "flate",
            &mut sink,
            FlateAction::Deflate,
            8,
            Some(10),
        )
        .unwrap();
        flate.write(b"").unwrap();
        flate.finish().unwrap();
        drop(flate);
        assert!(sink.get_buffer().unwrap().is_empty());
    }

    #[test]
    fn public_pl_flate_boundary_delegates_to_the_canonical_stage() {
        let _guard = lock_compression_level_for_tests();
        Flate::set_compression_level(1).unwrap();
        let mut sink = Buffer::new("sink", None);
        let mut flate = Flate::new("public flate", &mut sink, FlateAction::Deflate).unwrap();
        assert_eq!(flate.identifier(), "public flate");
        flate.write(b"public boundary").unwrap();
        flate.finish().unwrap();
        drop(flate);
        assert!(!sink.get_buffer().unwrap().is_empty());
        FlateStage::set_compression_level(-1).unwrap();
    }

    #[test]
    fn deflate_reads_process_level_at_first_nonempty_write() {
        let _guard = lock_compression_level_for_tests();
        let input = b"abcdefghijklmnopqrstuvwabcdefghijklmnopqrstuvwabcdefghijklmnopqrstuvw\
            abcdefghijklmnopqrstuvwabcdefghijklmnopqrstuvwabcdefghijklmnopqrstuvw";
        let changed_after_new = deflate_after_level_change(input, -1, 1);
        let level_one = deflate_after_level_change(input, 1, 1);
        let level_nine = deflate_after_level_change(input, 9, 9);
        FlateStage::set_compression_level(-1).unwrap();

        assert_eq!(changed_after_new, level_one);
        assert_ne!(level_one, level_nine);
    }

    #[test]
    fn codec_finish_error_still_finishes_downstream_and_keeps_first_error() {
        let mut sink = FinishFaultSink::default();
        let mut flate = FlateStage::new("inflate", &mut sink, FlateAction::Inflate, 8).unwrap();
        flate.write(b"not zlib").unwrap_or(());
        let err = flate.finish().unwrap_err();
        assert!(matches!(err, PipelineError::Runtime(_)));
        assert_eq!(
            err.to_string(),
            "inflate: inflate: data: incorrect header check"
        );
        drop(flate);
        assert_eq!(sink.finishes, 1);
    }

    #[test]
    fn zero_output_buffer_is_rejected_as_runtime_error() {
        let mut sink = RecordingSink::default();
        let err = FlateStage::new("flate", &mut sink, FlateAction::Inflate, 0)
            .err()
            .unwrap();
        assert!(matches!(err, PipelineError::Runtime(_)));
        assert_eq!(
            err.to_string(),
            "Pl_Flate: output buffer size must be greater than zero"
        );
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn output_buffer_larger_than_zlibs_u32_domain_is_rejected_before_allocation() {
        let mut sink = RecordingSink::default();
        let err = FlateStage::new(
            "oversized flate",
            &mut sink,
            FlateAction::Inflate,
            u32::MAX as usize + 1,
        )
        .err()
        .expect("the zlib output-buffer domain ends at u32::MAX");
        assert!(matches!(err, PipelineError::Runtime(_)));
        assert_eq!(
            err.message(),
            "Pl_Flate: zlib doesn't support buffer sizes larger than unsigned int"
        );
        assert!(sink.chunks.is_empty());
        assert_eq!(sink.finishes, 0);
    }

    #[test]
    fn qpdf_buf_error_vector_warns_after_preserving_valid_output() {
        // Generated by the task's qpdf 11.9.0 Pl_Flate oracle probe from
        // compress2("a"), truncated at the independently observed boundary.
        const ENCODED_PREFIX: [u8; 4] = [0x78, 0x9c, 0x4b, 0x04];
        let warnings = Rc::new(RefCell::new(Vec::new()));
        let mut sink = RecordingSink::default();
        {
            let mut flate = FlateStage::new("inflate", &mut sink, FlateAction::Inflate, 1).unwrap();
            let observed = Rc::clone(&warnings);
            flate.set_warn_callback(move |message, code| {
                observed.borrow_mut().push((message.to_owned(), code));
                Ok(())
            });
            flate.write(&ENCODED_PREFIX).unwrap();
        }

        assert_eq!(sink.chunks.concat(), b"a");
        assert_eq!(
            *warnings.borrow(),
            [(
                "input stream is complete but output may still be valid".to_owned(),
                -5
            )]
        );
    }

    #[test]
    fn qpdf_incorrect_data_check_vector_preserves_complete_output() {
        // Generated by the task's qpdf 11.9.0 Pl_Flate oracle probe by
        // corrupting only compress2("checksum payload")'s Adler-32 trailer.
        const BAD_CHECKSUM: [u8; 24] = [
            0x78, 0x9c, 0x4b, 0xce, 0x48, 0x4d, 0xce, 0x2e, 0x2e, 0xcd, 0x55, 0x28, 0x48, 0xac,
            0xcc, 0xc9, 0x4f, 0x4c, 0x01, 0x00, 0x36, 0x17, 0x06, 0x5f,
        ];
        let decoded = inflate_chunks([BAD_CHECKSUM.as_slice()], 3).unwrap();
        assert_eq!(decoded, b"checksum payload");
    }

    #[test]
    fn inflate_data_errors_carry_the_zlib_detail_on_every_backend() {
        // qpdf reports zlib's `strm.msg` detail rather than the generic
        // return-code name: `qpdf --check` on qtest's fuzz-16214 prints
        // "... inflate: data: invalid code lengths set". Both the default
        // zlib-rs codec and the qpdf-zlib compat backend must reach that text,
        // so this assertion runs unconditionally under either feature set.
        const INVALID_STORED_BLOCK: [u8; 11] = [
            0x78, 0x01, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01,
        ];
        let mut sink = RecordingSink::default();
        let mut flate = FlateStage::new("inflate", &mut sink, FlateAction::Inflate, 3).unwrap();
        let err = flate.write(&INVALID_STORED_BLOCK).unwrap_err();
        assert_eq!(
            err.to_string(),
            "inflate: inflate: data: invalid stored block lengths"
        );
    }

    #[test]
    fn corrupt_deflate_body_is_not_suppressed_as_a_checksum_error() {
        // A zlib header followed by a final stored block whose LEN/NLEN pair is
        // invalid, plus four trailer-shaped bytes. This must remain a codec
        // error rather than being confused with qpdf's checksum-only exception.
        const INVALID_STORED_BLOCK: [u8; 11] = [
            0x78, 0x01, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01,
        ];
        let mut sink = RecordingSink::default();
        let mut flate = FlateStage::new("inflate", &mut sink, FlateAction::Inflate, 3).unwrap();
        let err = flate.write(&INVALID_STORED_BLOCK).unwrap_err();
        assert!(matches!(err, PipelineError::Runtime(_)));
        assert!(err.to_string().starts_with("inflate: inflate: data: "));
    }

    #[test]
    fn codec_error_keeps_forwarded_prefix_and_finishes_downstream_once() {
        let (encoded, decoded_prefix) = valid_prefix_then_invalid_stored_block();
        let mut sink = RecordingSink::default();
        {
            let mut flate =
                FlateStage::new("stream inflate", &mut sink, FlateAction::Inflate, 65_536).unwrap();
            let error = flate.write(&encoded).unwrap_err();
            assert!(
                error
                    .message()
                    .starts_with("stream inflate: inflate: data:"),
                "{error}"
            );
            let _ = flate.finish();
        }

        assert_eq!(sink.chunks.concat(), decoded_prefix[..65_536]);
        assert_eq!(sink.finishes, 1);
    }

    #[test]
    fn small_cinfo_distance_257_matches_qpdf_compatibility() {
        let encoded = small_window_distance_vector();
        let decoded = inflate_chunks([encoded.as_slice()], 17).unwrap();
        assert_eq!(decoded, vec![b'A'; 260]);
    }

    #[test]
    fn zlib_header_errors_follow_qpdf_libz_precedence() {
        for (header, detail) in [
            ([0x79, 0x00], "incorrect header check"),
            ([0x88, 0x00], "incorrect header check"),
            ([0x78, 0x00], "incorrect header check"),
            ([0x79, 0x18], "unknown compression method"),
            ([0x88, 0x1c], "invalid window size"),
        ] {
            let mut sink = RecordingSink::default();
            assert_eq!(sink.identifier(), "recording");
            let mut flate = FlateStage::new("inflate", &mut sink, FlateAction::Inflate, 3).unwrap();
            let err = flate.write(&header).unwrap_err();
            assert!(matches!(err, PipelineError::Runtime(_)));
            assert_eq!(err.message(), format!("inflate: inflate: data: {detail}"));
        }
    }

    #[test]
    fn fdict_header_only_waits_for_dictid_then_finish_warns() {
        let warnings = Rc::new(RefCell::new(Vec::new()));
        let mut sink = RecordingSink::default();
        {
            let mut flate =
                FlateStage::new("oracle inflate", &mut sink, FlateAction::Inflate, 3).unwrap();
            let observed = Rc::clone(&warnings);
            flate.set_warn_callback(move |message, code| {
                observed.borrow_mut().push((message.to_owned(), code));
                Ok(())
            });
            flate.write(&[0x78, 0x20]).unwrap();
            flate.finish().unwrap();
        }
        assert_eq!(
            warnings.borrow().as_slice(),
            [(BUF_ERROR_WARNING.to_owned(), Z_BUF_ERROR)]
        );
        assert_eq!(sink.finishes, 1);
        assert!(sink.chunks.is_empty());
    }

    #[test]
    fn incomplete_fdict_dictid_waits_across_chunks_then_finish_warns() {
        let warnings = Rc::new(RefCell::new(Vec::new()));
        let mut sink = RecordingSink::default();
        {
            let mut flate =
                FlateStage::new("oracle inflate", &mut sink, FlateAction::Inflate, 3).unwrap();
            let observed = Rc::clone(&warnings);
            flate.set_warn_callback(move |message, code| {
                observed.borrow_mut().push((message.to_owned(), code));
                Ok(())
            });
            flate.write(&[0x78]).unwrap();
            flate.write(&[0x20, 0x00]).unwrap();
            flate.write(&[0x00, 0x00]).unwrap();
            flate.finish().unwrap();
        }
        assert_eq!(
            warnings.borrow().as_slice(),
            [(BUF_ERROR_WARNING.to_owned(), Z_BUF_ERROR)]
        );
        assert_eq!(sink.finishes, 1);
        assert!(sink.chunks.is_empty());
    }

    #[test]
    fn complete_fdict_dictid_reports_qpdf_unknown_error_two() {
        let mut sink = RecordingSink::default();
        let mut flate =
            FlateStage::new("oracle inflate", &mut sink, FlateAction::Inflate, 3).unwrap();
        let err = flate
            .write(&[0x78, 0x20, 0x00, 0x00, 0x00, 0x01])
            .unwrap_err();
        assert!(matches!(err, PipelineError::Runtime(_)));
        assert_eq!(
            err.message(),
            "oracle inflate: inflate: data: zlib unknown error (2)"
        );
        drop(flate);
        assert!(sink.chunks.is_empty());
    }

    #[test]
    fn fdict_dictid_error_occurs_only_after_fourth_dictid_byte_for_every_split() {
        const FDICT_STREAM: [u8; 6] = [0x78, 0x20, 0x00, 0x00, 0x00, 0x01];

        for split in 1..FDICT_STREAM.len() {
            let mut sink = RecordingSink::default();
            let mut flate =
                FlateStage::new("oracle inflate", &mut sink, FlateAction::Inflate, 3).unwrap();
            flate.write(&FDICT_STREAM[..split]).unwrap();
            let err = flate.write(&FDICT_STREAM[split..]).unwrap_err();
            assert!(matches!(err, PipelineError::Runtime(_)));
            assert_eq!(
                err.message(),
                "oracle inflate: inflate: data: zlib unknown error (2)"
            );
        }
    }

    #[test]
    fn fdict_finish_keeps_local_error_and_still_finishes_downstream() {
        let mut sink = FinishFaultSink::default();
        let mut flate =
            FlateStage::new("oracle inflate", &mut sink, FlateAction::Inflate, 3).unwrap();
        assert_eq!(
            flate
                .write(&[0x78, 0x20, 0x00, 0x00, 0x00, 0x01])
                .unwrap_err()
                .message(),
            "oracle inflate: inflate: data: zlib unknown error (2)"
        );

        let err = flate.finish().unwrap_err();
        assert!(matches!(err, PipelineError::Runtime(_)));
        assert_eq!(
            err.message(),
            "oracle inflate: inflate: data: zlib unknown error (2)"
        );
        drop(flate);
        assert_eq!(sink.finishes, 1);
    }

    #[test]
    fn failed_fdict_finish_retains_qpdf_state_for_repeat_finish_and_write() {
        const FDICT_STREAM: [u8; 6] = [0x78, 0x20, 0x00, 0x00, 0x00, 0x01];
        const EXPECTED: &str = "oracle inflate: inflate: data: zlib unknown error (2)";

        let mut sink = RecordingSink::default();
        let mut flate =
            FlateStage::new("oracle inflate", &mut sink, FlateAction::Inflate, 3).unwrap();
        assert_eq!(
            flate.write(&FDICT_STREAM).unwrap_err().to_string(),
            EXPECTED
        );
        assert_eq!(flate.finish().unwrap_err().to_string(), EXPECTED);
        assert_eq!(flate.finish().unwrap_err().to_string(), EXPECTED);
        assert_eq!(flate.write(b"x").unwrap_err().to_string(), EXPECTED);
        drop(flate);
        assert_eq!(sink.finishes, 2);
    }

    #[test]
    fn split_header_and_trailer_are_consumed_incrementally() {
        let encoded = deflate_chunks(&[b"split framing"], 5).unwrap();
        let trailer_start = encoded.len() - 4;
        let mut sink = Buffer::new("sink", None);
        {
            let mut flate = FlateStage::new("inflate", &mut sink, FlateAction::Inflate, 3).unwrap();
            flate.write(&encoded[..1]).unwrap();
            flate.write(&encoded[1..trailer_start + 2]).unwrap();
            flate.write(&encoded[trailer_start + 2..]).unwrap();
            flate.finish().unwrap();
        }
        assert_eq!(sink.get_buffer().unwrap(), b"split framing");
    }

    #[test]
    fn inflate_accepts_zero_output_body_prefix_and_ignores_bytes_after_trailer() {
        let encoded = deflate_chunks(&[b"framing with trailing bytes"], 5).unwrap();
        let mut final_chunk = encoded[3..].to_vec();
        final_chunk.extend_from_slice(b"ignored");
        let mut sink = RecordingSink::default();
        {
            let mut flate = FlateStage::new("inflate", &mut sink, FlateAction::Inflate, 3).unwrap();
            flate.write(&encoded[..2]).unwrap();
            flate.write(&encoded[2..3]).unwrap();
            flate.write(&final_chunk).unwrap();
            flate.finish().unwrap();
        }
        assert_eq!(sink.chunks.concat(), b"framing with trailing bytes");
    }

    #[test]
    fn finish_with_incomplete_header_warns_and_finishes_downstream() {
        let warnings = Rc::new(RefCell::new(Vec::new()));
        let mut sink = RecordingSink::default();
        {
            let mut flate = FlateStage::new("inflate", &mut sink, FlateAction::Inflate, 3).unwrap();
            let observed = Rc::clone(&warnings);
            flate.set_warn_callback(move |message, code| {
                observed.borrow_mut().push((message.to_owned(), code));
                Ok(())
            });
            flate.write(&[0x78]).unwrap();
            flate.finish().unwrap();
        }
        assert_eq!(
            warnings.borrow().as_slice(),
            [(BUF_ERROR_WARNING.to_owned(), -5)]
        );
        assert_eq!(sink.finishes, 1);
    }

    #[test]
    fn finish_with_incomplete_trailer_warns_after_preserving_output() {
        let encoded = deflate_chunks(&[b"truncated trailer"], 5).unwrap();
        let warnings = Rc::new(RefCell::new(Vec::new()));
        let mut sink = RecordingSink::default();
        {
            let mut flate = FlateStage::new("inflate", &mut sink, FlateAction::Inflate, 3).unwrap();
            let observed = Rc::clone(&warnings);
            flate.set_warn_callback(move |message, code| {
                observed.borrow_mut().push((message.to_owned(), code));
                Ok(())
            });
            flate.write(&encoded[..encoded.len() - 2]).unwrap();
            flate.finish().unwrap();
        }
        assert_eq!(sink.chunks.concat(), b"truncated trailer");
        assert_eq!(
            warnings.borrow().as_slice(),
            [(BUF_ERROR_WARNING.to_owned(), -5)]
        );
        assert_eq!(sink.finishes, 1);
    }

    #[test]
    fn buf_error_without_callback_is_nonfatal() {
        const ENCODED_PREFIX: [u8; 4] = [0x78, 0x9c, 0x4b, 0x04];
        let mut sink = RecordingSink::default();
        let mut flate = FlateStage::new("inflate", &mut sink, FlateAction::Inflate, 1).unwrap();
        flate.write(&ENCODED_PREFIX).unwrap();
        drop(flate);
        assert_eq!(sink.chunks.concat(), b"a");
    }

    #[test]
    fn downstream_finish_error_is_returned_when_local_finish_succeeds() {
        let mut sink = FinishFaultSink::default();
        let mut flate = FlateStage::new("flate", &mut sink, FlateAction::Deflate, 8).unwrap();
        flate.write(b"x").unwrap();
        let err = flate.finish().unwrap_err();
        assert!(matches!(err, PipelineError::Logic(_)));
        assert_eq!(err.to_string(), "finish-fault: finish failed");
        drop(flate);
        assert_eq!(sink.finishes, 1);
    }

    #[test]
    fn finish_callback_logic_is_reconstructed_as_runtime_like_qpdf() {
        let mut sink = RecordingSink::default();
        let mut flate = FlateStage::new("inflate", &mut sink, FlateAction::Inflate, 3).unwrap();
        flate.set_warn_callback(|_, _| {
            Err(PipelineError::logic(
                "warning consumer: finish callback rejected warning",
            ))
        });
        flate.write(&[0x78]).unwrap();

        let err = flate.finish().unwrap_err();
        assert!(matches!(err, PipelineError::Runtime(_)));
        assert_eq!(
            err.to_string(),
            "warning consumer: finish callback rejected warning"
        );
        drop(flate);
        assert_eq!(sink.finishes, 1);
    }

    #[test]
    fn finish_downstream_write_logic_is_reconstructed_as_runtime_like_qpdf() {
        let armed = Rc::new(Cell::new(false));
        let mut sink = ArmedWriteFaultSink {
            armed: Rc::clone(&armed),
            finishes: 0,
        };
        let mut flate = FlateStage::new("flate", &mut sink, FlateAction::Deflate, 8).unwrap();
        flate.write(b"x").unwrap();
        armed.set(true);

        let err = flate.finish().unwrap_err();
        assert!(matches!(err, PipelineError::Runtime(_)));
        assert_eq!(err.to_string(), "armed-write-fault: write failed");
        drop(flate);
        assert_eq!(sink.finishes, 1);
    }

    #[test]
    fn write_after_inflate_stream_end_is_not_write_after_finish() {
        let encoded = deflate_chunks(&[b"ended"], 8).unwrap();
        let mut sink = Buffer::new("sink", None);
        {
            let mut flate = FlateStage::new("inflate", &mut sink, FlateAction::Inflate, 2).unwrap();
            flate.write(&encoded).unwrap();
            flate.write(b"ignored").unwrap();
            flate.finish().unwrap();
        }
        assert_eq!(sink.get_buffer().unwrap(), b"ended");
    }

    #[test]
    fn repeated_finish_only_repeats_downstream_finish_and_stays_terminal() {
        let mut sink = RecordingSink::default();
        {
            let mut flate = FlateStage::new("flate", &mut sink, FlateAction::Deflate, 8).unwrap();
            assert_eq!(flate.identifier(), "flate");
            flate.write(b"").unwrap();
            flate.write(b"x").unwrap();
            flate.finish().unwrap();
            flate.finish().unwrap();
            assert!(matches!(
                flate.write(b"y").unwrap_err(),
                PipelineError::Logic(_)
            ));
        }
        assert_eq!(sink.finishes, 2);
    }

    #[test]
    fn warn_callback_error_propagates_unchanged_like_qpdf() {
        const ENCODED_PREFIX: [u8; 4] = [0x78, 0x9c, 0x4b, 0x04];
        let mut sink = RecordingSink::default();
        let mut flate = FlateStage::new("inflate", &mut sink, FlateAction::Inflate, 1).unwrap();
        flate.set_warn_callback(|_, _| {
            Err(PipelineError::logic(
                "warning consumer: callback rejected warning",
            ))
        });

        let err = flate.write(&ENCODED_PREFIX).unwrap_err();
        assert_eq!(
            err.to_string(),
            "warning consumer: callback rejected warning"
        );
        assert!(matches!(err, PipelineError::Logic(_)));
    }

    #[test]
    fn malformed_input_is_a_qpdf_runtime_error() {
        let mut sink = RecordingSink::default();
        let mut flate = FlateStage::new("inflate", &mut sink, FlateAction::Inflate, 8).unwrap();
        let err = flate.write(b"not zlib").unwrap_err();
        assert!(matches!(err, PipelineError::Runtime(_)));
        assert_eq!(
            err.to_string(),
            "inflate: inflate: data: incorrect header check"
        );
    }
}
