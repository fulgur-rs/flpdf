#![forbid(unsafe_code)]

mod arg_parser;

use clap::{Args as ClapArgs, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use flpdf::fix_qdf_to;
use flpdf::job::{Job, JobExitCode};
use flpdf::pipeline::{Flate, FlateAction, Pipeline, StdioFile};
use flpdf::qutil::same_file as qpdf_same_file;
use flpdf::writer::DecodeLevel as StreamDecodeLevel;
#[cfg(test)]
use flpdf::PasswordWriteNotice;
use flpdf::{
    CompressStreams, CopyEncryptionSource, EncryptParams, Error, Logger, NewlineBeforeEndstream,
    ObjectStreamMode, PasswordMode, Pdf, PdfOpenOptions, PdfVersion, StreamDataMode, UsageError,
    WriterConfiguration,
};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{BufReader, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

type CliResult<T> = Result<T, Box<dyn std::error::Error>>;

/// CLI-owned writer configuration. The library's lower-level option bridge is
/// intentionally private; final CLI output is configured through QPDFJob.
#[derive(Debug, Clone)]
struct WriterOptions {
    object_streams: ObjectStreamMode,
    /// Explicit `--compress-streams` value; `None` preserves qpdf's default
    /// without overriding an explicitly selected stream-data mode.
    compress_streams: Option<CompressStreams>,
    content_normalization: bool,
    content_normalization_set: bool,
    qdf: bool,
    preserve_unreferenced_objects: bool,
    newline_before_endstream: NewlineBeforeEndstream,
    stream_data: Option<StreamDataMode>,
    decode_level: StreamDecodeLevel,
    decode_level_set: bool,
    recompress_flate: bool,
    compression_level: Option<i32>,
    static_id: bool,
    deterministic_id: bool,
    static_aes_iv: bool,
    no_original_object_ids: bool,
    input_version_floor: Option<PdfVersion>,
    min_version: Option<String>,
    min_extension_level: Option<i64>,
    force_version: Option<String>,
    force_extension_level: Option<i64>,
    encrypt: Option<EncryptParams>,
    copy_encryption: Option<CopyEncryptionSource>,
    preserve_encryption: bool,
}

impl Default for WriterOptions {
    fn default() -> Self {
        Self {
            object_streams: ObjectStreamMode::Preserve,
            compress_streams: None,
            content_normalization: false,
            content_normalization_set: false,
            qdf: false,
            preserve_unreferenced_objects: false,
            newline_before_endstream: NewlineBeforeEndstream::Never,
            stream_data: None,
            decode_level: StreamDecodeLevel::None,
            decode_level_set: false,
            recompress_flate: false,
            compression_level: None,
            static_id: false,
            deterministic_id: false,
            static_aes_iv: false,
            no_original_object_ids: false,
            input_version_floor: None,
            min_version: None,
            min_extension_level: None,
            force_version: None,
            force_extension_level: None,
            encrypt: None,
            copy_encryption: None,
            preserve_encryption: true,
        }
    }
}

/// Builds a [`WriterConfiguration`] without normalizing encryption passwords
/// or checking for weak crypto (qpdf's `maybeFixWritePassword` and the
/// weak-crypto refusal that follows it in `QPDFJob::setEncryptionOptions`,
/// `QPDFJob.cc:2655-2723,2748-2761`).
///
/// Callers that pass the result to [`Job::write_qpdf`] must use this
/// instead of [`writer_configuration`]: `write_qpdf`'s own write stage
/// already performs qpdf's write-time password normalization, notice
/// emission, and weak-crypto refusal in that order (mirroring
/// `setEncryptionOptions`), so calling both would normalize the same
/// password bytes twice — the second pass would reject the already-
/// transcoded bytes from the first as invalid UTF-8 — and would also check
/// weak crypto before normalization instead of after.
fn writer_configuration_unnormalized(
    options: &WriterOptions,
    linearize: bool,
    linearize_pass1: Option<&Path>,
) -> CliResult<WriterConfiguration> {
    let mut configuration = WriterConfiguration::default();
    configuration.set_object_stream_mode(options.object_streams);
    if let Some(mode) = options.stream_data {
        configuration.set_stream_data_mode(mode);
    }
    if let Some(mode) = options.compress_streams {
        configuration.set_compress_streams(matches!(mode, CompressStreams::Yes));
    }
    // qpdf keeps the job's generalized decode default for inspection consumers,
    // but only forwards it to QPDFWriter when decode_level_set is true
    // (`QPDFJob.cc:2847-2875`). Do not infer a writer decode request from the
    // create-stage --generate-appearances transformation.
    if options.decode_level_set {
        configuration.set_decode_level(options.decode_level);
    }
    configuration.set_recompress_flate(options.recompress_flate);
    if let Some(level) = options.compression_level {
        configuration.set_compression_level(level);
    }
    configuration.set_qdf_mode(options.qdf && !linearize);
    configuration.set_linearization(linearize);
    if let Some(path) = linearize_pass1 {
        configuration.set_linearization_pass1_filename(path.to_path_buf());
    }
    if options.content_normalization_set {
        configuration.set_content_normalization(options.content_normalization);
    }
    configuration.set_preserve_unreferenced_objects(options.preserve_unreferenced_objects);
    configuration.set_newline_before_endstream(matches!(
        options.newline_before_endstream,
        NewlineBeforeEndstream::Yes
    ));
    configuration.set_static_id(options.static_id);
    configuration.set_deterministic_id(options.deterministic_id);
    configuration.set_static_aes_iv(options.static_aes_iv);
    configuration.set_suppress_original_object_ids(options.no_original_object_ids);
    configuration.set_preserve_encryption(options.preserve_encryption);
    if let Some(version) = options.input_version_floor {
        let (version, extension_level) = version.get_version();
        configuration.set_minimum_pdf_version_with_extension_level(version, extension_level);
    }
    if let Some(version) = options.min_version.as_deref() {
        if let Some(extension_level) = options.min_extension_level {
            configuration.set_minimum_pdf_version_with_extension_level(version, extension_level);
        } else {
            configuration.set_minimum_pdf_version(version);
        }
    }
    if let Some(version) = options.force_version.as_deref() {
        if let Some(extension_level) = options.force_extension_level {
            configuration.force_pdf_version_with_extension_level(version, extension_level);
        } else {
            configuration.force_pdf_version(version);
        }
    }
    if let Some(params) = options.encrypt.clone() {
        configuration.set_encryption_parameters(params);
    }
    if let Some(source) = options.copy_encryption.clone() {
        configuration.copy_encryption_parameters(source);
    }
    Ok(configuration)
}

/// Emit qpdf's per-password write diagnostics in the order returned by
/// `QPDFJob::maybeFixWritePassword` (`QPDFJob.cc:2696-2710`). The logger is
/// injected so the direct CLI boundary remains fallible under custom sinks.
#[cfg(test)]
fn emit_password_write_notices(
    logger: &Logger,
    prefix: &str,
    notices: impl IntoIterator<Item = PasswordWriteNotice>,
    verbose: bool,
) -> CliResult<()> {
    for notice in notices {
        match notice {
            PasswordWriteNotice::Info if verbose => {
                logger.info(format!(
                    "{prefix}: automatically converting Unicode password to single-byte encoding as required for 40-bit or 128-bit encryption\n"
                ))?;
            }
            PasswordWriteNotice::Warning => {
                logger.error(format!(
                    "{prefix}: WARNING: supplied password looks like a Unicode password with characters not allowed in passwords for 40-bit and 128-bit encryption; most readers will not be able to open this file with the supplied password. (Use --password-mode=bytes to suppress this warning and use the password anyway.)\n"
                ))?;
            }
            PasswordWriteNotice::None | PasswordWriteNotice::Info => {}
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// qpdf-compatible exit-code infrastructure
//
// Source: qpdf manual §"Exit Status"
//   https://qpdf.readthedocs.io/en/stable/cli.html#exit-status
// Confirmed by qpdf C header (qpdf/include/qpdf/Constants.h):
//   qpdf_exit_success  = 0   (no errors or warnings)
//   qpdf_exit_error    = 2   (errors found)
//   qpdf_exit_warning  = 3   (warnings found, no errors)
//
// Note: exit code 1 is intentionally unused by qpdf (shells use it for
// command-not-found); flpdf follows the same convention.
//
// Each subcommand expresses its exit-code semantics by constructing a
// `CliExitError` with the appropriate
// `ExitCode` variant — the enum is generic enough for `--is-encrypted` (0/2)
// and `--requires-password` (0/2/3) once those subcommands are added.
// ---------------------------------------------------------------------------

/// The CLI's process exit status.
///
/// The variant names describe what a normal job reports; the numeric values
/// are what actually reaches the shell, and a few subcommands reuse them for
/// their own classification results rather than for errors or warnings --
/// `--is-encrypted` exits 2 for an unencrypted file, and
/// `--requires-password` exits 3 when the supplied password is correct.
/// Each such construction site documents its own meaning.
///
/// - `Ok` = 0: success, no errors or warnings
/// - `Errors` = 2: errors detected (file invalid / unprocessable)
/// - `Warnings` = 3: warnings found but no errors (recoverable issues)
///
/// qpdf correspondence: `qpdf_exit_code_e` from `qpdf/include/qpdf/Constants.h`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitCode {
    /// 0 — no errors or warnings detected.
    Ok = 0,
    /// 2 — errors found; file could not be fully processed.
    Errors = 2,
    /// 3 — warnings found (recoverable issues) but no hard errors.
    Warnings = 3,
}

impl ExitCode {
    pub fn as_i32(self) -> i32 {
        self as i32
    }
}

/// An error type that carries an explicit [`ExitCode`] so that `main()` can
/// use that code rather than defaulting to 2.
///
/// Use this (instead of a plain string error) whenever a CLI path needs to
/// communicate a specific exit code to the shell (e.g. `--check` warning-only
/// result → 3).  All other `CliResult::Err` values fall back to exit 2 via
/// the existing generic handler in `main()`.
#[derive(Debug)]
pub struct CliExitError {
    /// The exit code to pass to `std::process::exit`.
    pub code: ExitCode,
    /// Human-readable message printed to stderr.
    pub message: String,
}

impl std::fmt::Display for CliExitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for CliExitError {}

#[derive(Debug)]
struct CliRawExitError {
    code: ExitCode,
    message: Vec<u8>,
}

impl std::fmt::Display for CliRawExitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", String::from_utf8_lossy(&self.message))
    }
}

impl std::error::Error for CliRawExitError {}

#[derive(Debug)]
struct CliPathError {
    path: Vec<u8>,
    operation: Option<&'static str>,
    message: String,
    source: Box<dyn std::error::Error>,
}

impl std::fmt::Display for CliPathError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(operation) = self.operation {
            write!(formatter, "{operation} ")?;
        }
        write!(
            formatter,
            "{}: {}",
            String::from_utf8_lossy(&self.path),
            self.message
        )
    }
}

impl std::error::Error for CliPathError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.source.as_ref())
    }
}

#[derive(Debug, Parser)]
#[command(name = "flpdf")]
#[command(about = "Pure Rust qpdf-style PDF tool")]
/// flpdf's native subcommands. qpdf has no subcommands: every invocation
/// whose first argument is not one of these goes to [`run_qpdf_job`].
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
enum Commands {
    #[command(about = "Validate PDF structure and report diagnostics")]
    Check(CheckCommand),
    #[command(
        name = "check-linearization",
        about = "Validate linearization structure (param dict, hint stream, offsets)"
    )]
    CheckLinearization(CheckLinearizationCommand),
    #[command(about = "Show page structure summary or detail")]
    Pages(PagesCommand),
    #[command(about = "Create a PDF in QDF form (alias of top-level `--qdf`)")]
    Qdf(QdfCommand),
    #[command(
        name = "qdf-fix",
        about = "Repair stream /Length, xref offsets, /Size and startxref in a hand-edited QDF file (qpdf fix-qdf equivalent)"
    )]
    QdfFix(QdfFixCommand),
    #[command(
        name = "fix-qdf",
        about = "Repair a hand-edited QDF file like qpdf's fix-qdf ([infilename [outfilename]])"
    )]
    FixQdf(FixQdfCommand),
    #[command(
        name = "zlib-flate",
        about = "Compress or uncompress a raw zlib stream on stdin/stdout"
    )]
    ZlibFlate(ZlibFlateCommand),
    #[command(
        name = "show-encryption",
        about = "Show encryption parameters (qpdf --show-encryption compatible)",
        long_about = "\
Print a parseable, greppable encryption report for FILE.

The qpdf `--show-encryption` lines are emitted verbatim (`R = `, `P = `,
the `extract/print/modify ...: allowed|not allowed` block, and the
`stream/string/file encryption method:` lines for V>=4) so scripts that
including `User password = ...` and V<5 owner-password recovery. If the
password is wrong, qpdf's `Incorrect password supplied` line is emitted
before the parsed encryption report. If FILE is not encrypted, prints qpdf's
`File is not encrypted` and exits 0."
    )]
    ShowEncryption(EncryptionInspectCommand),
    #[command(
        name = "is-encrypted",
        about = "Exit 0 if FILE is encrypted, 2 if not (qpdf --is-encrypted)",
        long_about = "\
Silently exit 0 if FILE is encrypted, 2 if it is not encrypted. Works for
password-protected files even without the password. Mirrors qpdf
`--is-encrypted` (qpdf_exit_is_not_encrypted=2)."
    )]
    IsEncrypted(IsEncryptedCommand),
    #[command(
        name = "requires-password",
        about = "Exit 0/2/3 reporting whether a password is required (qpdf --requires-password)",
        long_about = "\
Silently exit reporting FILE's password requirement (qpdf
--requires-password):
  0 = encrypted and a password other than the one supplied is required
  2 = not encrypted (qpdf_exit_is_not_encrypted)
  3 = encrypted and the supplied/empty password opens it
      (qpdf_exit_correct_password)"
    )]
    RequiresPassword(EncryptionInspectCommand),
    #[command(
        name = "show-encryption-key",
        about = "Print the file encryption key as lowercase hex (qpdf --show-encryption-key)",
        long_about = "\
Authenticate FILE with the supplied/empty password, then print the
derived file encryption key as lowercase hex. Mirrors qpdf
`--show-encryption-key`. Errors (exit 2) if FILE is not encrypted or the
password is incorrect."
    )]
    ShowEncryptionKey(EncryptionInspectCommand),
}

/// Args for inspection subcommands that authenticate the document
/// (`show-encryption`, `requires-password`, `show-encryption-key`).
#[derive(Debug, ClapArgs)]
struct EncryptionInspectCommand {
    input: PathBuf,
    #[arg(long)]
    repair: bool,
    #[command(flatten)]
    password: PasswordArgs,
}

/// Args for `is-encrypted`. No password: qpdf detects encryption without
/// authenticating, so a password would be meaningless here.
#[derive(Debug, ClapArgs)]
struct IsEncryptedCommand {
    input: PathBuf,
    #[arg(long)]
    repair: bool,
    #[command(flatten)]
    recovery: RecoveryArgs,
}

#[derive(Debug, ClapArgs)]
struct CheckCommand {
    input: PathBuf,
    #[arg(long)]
    repair: bool,
    #[command(flatten)]
    password: PasswordArgs,
}

#[derive(Debug, ClapArgs)]
struct CheckLinearizationCommand {
    /// Input PDF file to validate.
    input: PathBuf,
}

#[derive(Debug, ClapArgs)]
struct PagesCommand {
    input: PathBuf,
    /// Print only the page count (qpdf --show-npages).
    #[arg(long = "show-npages")]
    show_npages: bool,
    #[arg(long)]
    repair: bool,
    #[command(flatten)]
    password: PasswordArgs,
}

#[derive(Debug, ClapArgs)]
struct QdfCommand {
    input: PathBuf,
    output: PathBuf,
    #[arg(long)]
    repair: bool,
    #[command(flatten)]
    password: PasswordArgs,
    /// Preserve input objects that are not reachable from trailer roots
    /// (qpdf `--preserve-unreferenced`).
    #[arg(long = "preserve-unreferenced")]
    preserve_unreferenced: bool,
}

/// Args for `qdf-fix` (qpdf `fix-qdf` equivalent). No password / no Pdf
/// open: fix_qdf operates byte-for-byte on a (possibly hand-edited) QDF file
/// and must not reparse or reformat it.
#[derive(Debug, ClapArgs)]
struct QdfFixCommand {
    input: PathBuf,
    output: PathBuf,
}

/// Args for the qpdf `fix-qdf` utility surface.
#[derive(Debug, ClapArgs)]
struct FixQdfCommand {
    /// `[infilename [outfilename]]`, `--version` or `--help`.
    #[arg(value_name = "ARG", allow_hyphen_values = true, num_args = 0..)]
    args: Vec<OsString>,
}

/// Args for the qpdf `zlib-flate` utility surface.
#[derive(Debug, ClapArgs)]
struct ZlibFlateCommand {
    /// `-uncompress`, `-compress`, or `-compress=n`.
    #[arg(value_name = "MODE", allow_hyphen_values = true, num_args = 0..)]
    modes: Vec<OsString>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
enum CliObjectStreamMode {
    #[default]
    Preserve,
    Disable,
    Generate,
}

impl From<CliObjectStreamMode> for ObjectStreamMode {
    fn from(value: CliObjectStreamMode) -> Self {
        match value {
            CliObjectStreamMode::Preserve => ObjectStreamMode::Preserve,
            CliObjectStreamMode::Disable => ObjectStreamMode::Disable,
            CliObjectStreamMode::Generate => ObjectStreamMode::Generate,
        }
    }
}

/// Stream data mode for `--stream-data` (qpdf-compatible).
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum CliStreamDataMode {
    /// Pass streams through verbatim — no decode or re-encode.
    Preserve,
    /// Decode streams and emit raw bytes (no /Filter).
    Uncompress,
    /// Decode streams and re-encode with /FlateDecode.
    Compress,
}

impl From<CliStreamDataMode> for StreamDataMode {
    fn from(v: CliStreamDataMode) -> Self {
        match v {
            CliStreamDataMode::Preserve => StreamDataMode::Preserve,
            CliStreamDataMode::Uncompress => StreamDataMode::Uncompress,
            CliStreamDataMode::Compress => StreamDataMode::Compress,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, ClapArgs)]
struct RecoveryArgs {
    /// Ignore any cross-reference streams in the file, falling back to
    /// cross-reference tables or triggering document recovery.
    #[arg(long = "ignore-xref-streams")]
    ignore_xref_streams: bool,
    /// Avoid attempting to recover when errors are found in a file's
    /// cross reference table or stream lengths.
    #[arg(long = "suppress-recovery", conflicts_with = "repair")]
    suppress_recovery: bool,
}

#[derive(Debug, Clone, Default, ClapArgs)]
struct PasswordArgs {
    #[command(flatten)]
    recovery: RecoveryArgs,
    #[arg(skip)]
    verbose: bool,
    #[arg(skip)]
    raw_password: Option<Vec<u8>>,
    /// Password bytes for encrypted PDFs.
    #[arg(long, require_equals = true)]
    password: Option<OsString>,
    /// File containing password bytes. Only the first LF-delimited line is
    /// used; a trailing CR before that LF is stripped. `-` reads from stdin.
    #[arg(long = "password-file", value_name = "PATH", require_equals = true)]
    password_file: Option<PathBuf>,
    /// How qpdf-style password modes interpret --password bytes. On read
    /// paths, only `hex-bytes` transforms the bytes; `auto`, `bytes`, and
    /// `unicode` pass them through unchanged. Mirrors qpdf's flag.
    #[arg(long = "password-mode", value_enum, require_equals = true, default_value_t = CliPasswordMode::Auto, overrides_with = "password_mode")]
    password_mode: CliPasswordMode,
    /// Permit creating deprecated RC4-backed handlers and revision 5
    /// encryption. Reading existing weakly encrypted PDFs does not require it.
    #[arg(long = "allow-weak-crypto")]
    allow_weak_crypto: bool,
    /// Interpret --password as the precomputed file encryption key in hex,
    /// not a user/owner password (qpdf --password-is-hex-key).
    #[arg(
        long = "password-is-hex-key",
        long_help = "Interpret the --password value as the precomputed file \
encryption key encoded as hex, NOT a user or owner password. All \
password→key derivation (Algorithm 2 / 2.A / 2.B / 6 / 7) is skipped and the \
decoded bytes are used directly as the file key for stream/string \
decryption. Upper- or lower-case hex and embedded whitespace are accepted; \
the decoded key must be at most 32 bytes. Mirrors qpdf \
--password-is-hex-key. Pair with `show-encryption-key` to recover the key \
from a known password, then reopen the file with that key."
    )]
    password_is_hex_key: bool,
    /// Disable qpdf's alternate password-encoding recovery attempts.
    #[arg(
        long = "suppress-password-recovery",
        long_help = "Accepted for qpdf script compatibility. qpdf retries \
alternate password encodings (UTF-8 / PDFDocEncoding) when authentication \
fails; this flag disables that recovery."
    )]
    suppress_password_recovery: bool,
}

impl PasswordArgs {
    fn password_bytes(&self) -> Option<Vec<u8>> {
        self.raw_password.clone().or_else(|| {
            self.password
                .as_ref()
                .map(|password| arg_parser::os_bytes(password))
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
enum CliPasswordMode {
    #[default]
    Auto,
    Bytes,
    #[clap(name = "hex-bytes")]
    HexBytes,
    Unicode,
}

impl From<CliPasswordMode> for PasswordMode {
    fn from(value: CliPasswordMode) -> Self {
        match value {
            CliPasswordMode::Auto => PasswordMode::Auto,
            CliPasswordMode::Bytes => PasswordMode::Bytes,
            CliPasswordMode::HexBytes => PasswordMode::HexBytes,
            CliPasswordMode::Unicode => PasswordMode::Unicode,
        }
    }
}

fn preprocess_qpdf_args<T: Into<OsString>>(args: Vec<T>) -> CliResult<PreprocessedArgs> {
    let args = args.into_iter().map(Into::into).collect();
    let mut segment_handler = QpdfSegmentHandler;
    let parsed = arg_parser::ArgParser::from_command(cli_command())
        .parse_os_with_handler(args, &mut segment_handler)?;
    let arg_parser::ParsedArgs {
        residual_args,
        raw_residual_args,
        ..
    } = parsed;
    let password_file_is_last = password_file_is_last(&raw_residual_args);

    Ok(PreprocessedArgs {
        residual_args,
        raw_overrides: RawCliOverrides {
            password: (!password_file_is_last)
                .then(|| raw_option_value(&raw_residual_args, "password"))
                .flatten(),
            password_file_is_last,
        },
    })
}

fn password_file_is_last(args: &[arg_parser::RawArg]) -> bool {
    let mut last_is_file = false;
    let mut seen = false;
    let mut index = 1;
    while index < args.len() {
        let bytes = args[index].as_bytes();
        if bytes == b"--" {
            break;
        }
        if is_named_segment_option(bytes) {
            index += 1;
            while index < args.len() && args[index].as_bytes() != b"--" {
                index += 1;
            }
            index += usize::from(index < args.len());
            continue;
        }
        if bytes == b"--password" || bytes.starts_with(b"--password=") {
            seen = true;
            last_is_file = false;
        } else if bytes == b"--password-file" || bytes.starts_with(b"--password-file=") {
            seen = true;
            last_is_file = true;
        }
        index += 1;
    }
    seen && last_is_file
}

fn raw_option_value(args: &[arg_parser::RawArg], name: &str) -> Option<Vec<u8>> {
    let mut attached_prefix = b"--".to_vec();
    attached_prefix.extend_from_slice(name.as_bytes());
    let mut separate_option = b"--".to_vec();
    separate_option.extend_from_slice(name.as_bytes());
    let mut found = None;
    let mut index = 1;
    while index < args.len() {
        let bytes = args[index].as_bytes();
        if bytes == b"--" {
            break;
        }
        if is_named_segment_option(bytes) {
            index += 1;
            while index < args.len() && args[index].as_bytes() != b"--" {
                index += 1;
            }
            index += usize::from(index < args.len());
            continue;
        }
        if let Some(value) = bytes
            .strip_prefix(attached_prefix.as_slice())
            .and_then(|value| {
                value
                    .first()
                    .is_some_and(|byte| *byte == b'=')
                    .then(|| value[1..].to_vec())
            })
        {
            found = Some(value);
        } else if bytes == separate_option.as_slice() {
            if let Some(value) = args.get(index + 1) {
                found = Some(value.as_bytes().to_vec());
                index += 1;
            }
        }
        index += 1;
    }
    found
}

fn is_named_segment_option(bytes: &[u8]) -> bool {
    arg_parser::is_named_segment_option(bytes)
}

fn apply_raw_overrides(args: &mut Cli, overrides: RawCliOverrides) {
    let RawCliOverrides {
        password,
        password_file_is_last,
    } = overrides;
    if let Some(command) = args.command.as_mut() {
        match command {
            Commands::Check(command) => {
                command.password.raw_password = password.clone();
                if password_file_is_last {
                    command.password.password = None;
                }
            }
            Commands::Pages(command) => {
                command.password.raw_password = password.clone();
                if password_file_is_last {
                    command.password.password = None;
                }
            }
            Commands::Qdf(command) => {
                command.password.raw_password = password.clone();
                if password_file_is_last {
                    command.password.password = None;
                }
            }
            Commands::ShowEncryption(command)
            | Commands::RequiresPassword(command)
            | Commands::ShowEncryptionKey(command) => {
                command.password.raw_password = password.clone();
                if password_file_is_last {
                    command.password.password = None;
                }
            }
            Commands::CheckLinearization(_)
            | Commands::IsEncrypted(_)
            | Commands::QdfFix(_)
            | Commands::FixQdf(_)
            | Commands::ZlibFlate(_) => {}
        }
    }
}

// The flattened clap model is deep enough that constructing it can exhaust
// Windows' default process stack after a small option addition. Keep every
// production command-construction boundary on a grown stack; the returned
// command itself and all parsing behavior remain unchanged.
const CLI_COMMAND_STACK_RED_ZONE: usize = 4 * 1024 * 1024;
const CLI_COMMAND_STACK_GROWTH_SIZE: usize = 4 * 1024 * 1024;

fn cli_command() -> clap::Command {
    stacker::maybe_grow(
        CLI_COMMAND_STACK_RED_ZONE,
        CLI_COMMAND_STACK_GROWTH_SIZE,
        || arg_parser::configure_qpdf_repeatable_bare_options(Cli::command()),
    )
}

#[cfg(test)]
fn cli_parse_from(args: Vec<OsString>) -> Cli {
    cli_parse_from_mode(args, true)
}

fn cli_parse_from_mode(args: Vec<OsString>, native_subcommand_mode: bool) -> Cli {
    stacker::maybe_grow(
        CLI_COMMAND_STACK_RED_ZONE,
        CLI_COMMAND_STACK_GROWTH_SIZE,
        || {
            let command = if native_subcommand_mode {
                cli_command()
            } else {
                // clap has no public operation that removes generated
                // subcommands from a Command. Rename and hide them for the
                // qpdf-compat parse only, retaining the same generated argument
                // schema while making every positional obey qpdf's flat grammar.
                let mut disabled_index = 0;
                cli_command().mut_subcommands(|subcommand| {
                    let disabled_name: &'static str = Box::leak(
                        format!("__flpdf_qpdf_compat_native_subcommand_{disabled_index}")
                            .into_boxed_str(),
                    );
                    disabled_index += 1;
                    subcommand
                        .name(disabled_name)
                        .hide(true)
                        .alias(None)
                        .visible_alias(None)
                        .short_flag(None)
                        .short_flag_alias(None)
                        .visible_short_flag_alias(None)
                })
            };
            let matches = command.get_matches_from(args);
            Cli::from_arg_matches(&matches).unwrap_or_else(|error| error.exit())
        },
    )
}

/// Whether argv selects one of flpdf's native clap subcommands.
///
/// qpdf has no subcommands: every other invocation is qpdf's flat grammar and
/// goes to [`run_qpdf_job`]. The decision is made from the literal first
/// argument, before qpdf's `@file` expansion, because that expansion belongs
/// to the qpdf argv parser.
fn is_native_subcommand_invocation(raw_args: &[OsString]) -> bool {
    let Some(first) = raw_args.get(1).and_then(|arg| arg.to_str()) else {
        return false;
    };
    // qpdf-deviation: native subcommands have no qpdf counterpart.
    first == "help"
        || cli_command()
            .get_subcommands()
            .any(|command| command.get_name() == first)
}

/// qpdf's `qpdf/qpdf.cc` `realmain`: initialize one [`Job`] from argv,
/// run it, and exit with its exit code.
///
/// `QPDFUsage` goes through qpdf's `usageExit` block, and any other failure
/// is printed as `whoami: what` with exit status 2.
fn run_qpdf_job(raw_args: Vec<OsString>) -> ! {
    let mut argv = raw_args
        .iter()
        .map(|arg| arg_parser::os_bytes(arg))
        .collect::<Vec<_>>();
    // qtest and other harnesses run this binary under qpdf's name. qpdf
    // derives every diagnostic prefix from argv[0], so present that name as
    // argv[0] to the job.
    if let Some(name) = std::env::var_os("FLPDF_PROGNAME").filter(|name| !name.is_empty()) {
        argv[0] = arg_parser::os_bytes(&name);
    }
    let whoami = flpdf::qutil::get_whoami(&argv[0]).to_vec();
    let mut job = Job::new();
    let result = job.initialize_from_raw_argv(&argv).and_then(|()| job.run());
    match result {
        // `run` returns `getExitCode()`, or the status of an argument handler
        // that qpdf ends with `std::exit` (such as `--zopfli`).
        Ok(code) => std::process::exit(code.as_i32()),
        Err(flpdf::Error::Usage(error)) => {
            // qpdf.cc `usageExit`.
            let who = String::from_utf8_lossy(&whoami).into_owned();
            let mut message = format!("\n{who}: ").into_bytes();
            message.extend_from_slice(error.what_bytes());
            message.extend_from_slice(
                format!(
                    "\n\nFor help:\n  {who} --help=usage       usage information\n  \
{who} --help=topic       help on a topic\n  {who} --help=--option    help on an option\n  \
{who} --help             general help and a topic list\n\n"
                )
                .as_bytes(),
            );
            emit_logger_error(message);
            std::process::exit(2);
        }
        Err(error) => {
            let mut message = whoami;
            message.extend_from_slice(b": ");
            message.extend_from_slice(&error.what_bytes());
            message.push(b'\n');
            emit_logger_error(message);
            std::process::exit(2);
        }
    }
}

fn main() {
    // One private qpdf-style logger owns all document routes for this
    // invocation. It is deliberately distinct from the library process
    // default so later save/info routing can be configured as one unit.
    let _ = cli_logger();
    // Parse qpdf's argv grammar before clap parses feature values. The parser
    // preserves named segment boundaries and returns feature-neutral raw
    // tokens to the existing semantic consumers below.
    let raw_args: Vec<OsString> = std::env::args_os().collect();
    if raw_args
        .first()
        .is_some_and(|program| is_zlib_flate_program(program))
    {
        if let Err(error) = run_zlib_flate(&raw_args[1..], "zlib-flate", "zlib-flate") {
            let code = error
                .downcast_ref::<CliExitError>()
                .map_or(ExitCode::Errors, |error| error.code);
            std::process::exit(code.as_i32());
        }
        return;
    }
    if raw_args
        .first()
        .is_some_and(|program| is_fix_qdf_program(program))
    {
        let whoami = progname_from_argv0(raw_args.first().cloned());
        std::process::exit(run_fix_qdf(&raw_args[1..], &whoami));
    }
    if !is_native_subcommand_invocation(&raw_args) {
        run_qpdf_job(raw_args);
    }
    let preprocessed = match preprocess_qpdf_args(raw_args) {
        Ok(parsed) => parsed,
        Err(error) => {
            if let Some(usage_error) = find_usage_error(error.as_ref()) {
                usage_exit(usage_error);
            }
            emit_logger_error(format!("{}: {error}\n", progname()));
            std::process::exit(2);
        }
    };
    let PreprocessedArgs {
        residual_args,
        raw_overrides,
    } = preprocessed;
    let mut args = cli_parse_from_mode(residual_args, true);
    apply_raw_overrides(&mut args, raw_overrides);
    let Some(command) = args.command else {
        // cov:ignore-start: native mode always names a subcommand; clap
        // itself handles `help` and exits before returning here.
        usage_exit(&missing_input_usage_error());
        // cov:ignore-end
    };
    if let Err(error) = run_command(command) {
        exit_with_cli_error(error);
    }
}

/// Render a fatal CLI error in qpdf's `realmain` shape and exit.
///
/// qpdf catches every fatal job failure in one place (`qpdf/qpdf.cc:36-40`),
/// which prints `whoami: e.what()` and returns `EXIT_ERROR`. Routing every
/// fatal CLI error through a single renderer keeps a failure raised while
/// configuring the writer -- the `--copy-encryption` donor open reached from
/// `QPDFJob::setWriterOptions` (`libqpdf/QPDFJob.cc:2891-2899`) -- framed
/// exactly like a primary-input failure, as it is in qpdf.
fn exit_with_cli_error(error: Box<dyn std::error::Error>) -> ! {
    let _ = cli_logger().flush();
    if let Some(exit_err) = error.downcast_ref::<CliRawExitError>() {
        if !exit_err.message.is_empty() {
            let mut line = format!("\n{}: ", progname()).into_bytes();
            line.extend_from_slice(&exit_err.message);
            line.push(b'\n');
            emit_logger_error(line);
        }
        std::process::exit(exit_err.code.as_i32());
    }
    // If the error carries an explicit exit code (e.g. from run_check),
    // honour it.  Unknown/generic errors fall back to exit 2 (qpdf
    // convention for "error", unchanged from before this change).
    if let Some(exit_err) = error.downcast_ref::<CliExitError>() {
        // Only print a message when there is one; the caller may have
        // already printed its own summary (e.g. run_check prints the qpdf
        // "checking" block before returning exit 3 for warnings, and its
        // exit-2 path passes an empty message because the error diagnostics
        // were already printed in qpdf shape).
        if !exit_err.message.is_empty() {
            emit_logger_error(format!("\n{}: {}\n", progname(), exit_err.message));
        }
        std::process::exit(exit_err.code.as_i32());
    }
    if let Some(usage_error) = find_usage_error(error.as_ref()) {
        usage_exit(usage_error);
    }
    if let Some(message) = find_raw_error_message(error.as_ref()) {
        let mut line = progname().into_bytes();
        line.extend_from_slice(b": ");
        line.extend_from_slice(message);
        line.push(b'\n');
        emit_logger_error(line);
        std::process::exit(2);
    }
    // Every `FileIo` operation (open, rename, replace input, ...) renders its
    // path through the byte-preserving helper. Falling through to `Display`
    // would substitute U+FFFD for non-UTF-8 path bytes, which qpdf prints
    // verbatim in its `qpdf: <what()>` line (`qpdf/qpdf.cc:39-41`).
    if let Some(flpdf::Error::FileIo {
        operation,
        path,
        source,
    }) = error.downcast_ref::<flpdf::Error>()
    {
        let mut line = progname().into_bytes();
        line.extend_from_slice(b": ");
        line.extend_from_slice(operation.as_bytes());
        line.push(b' ');
        line.extend_from_slice(&path_description(path));
        line.extend_from_slice(b": ");
        line.extend_from_slice(qpdf_open_io_error_message(source).as_bytes());
        line.push(b'\n');
        emit_logger_error(line);
        std::process::exit(2);
    }
    if let Some(path_error) = error.downcast_ref::<CliPathError>() {
        let mut line = progname().into_bytes();
        line.extend_from_slice(b": ");
        if let Some(operation) = path_error.operation {
            line.extend_from_slice(operation.as_bytes());
            line.push(b' ');
        }
        line.extend_from_slice(&path_error.path);
        line.extend_from_slice(b": ");
        line.extend_from_slice(path_error.message.as_bytes());
        line.push(b'\n');
        emit_logger_error(line);
        std::process::exit(2);
    }
    emit_logger_error(format!("{}: {error}\n", progname()));
    std::process::exit(2);
}

fn find_usage_error<'a>(error: &'a (dyn std::error::Error + 'static)) -> Option<&'a UsageError> {
    if let Some(usage_error) = error.downcast_ref::<UsageError>() {
        return Some(usage_error);
    }
    if let Some(Error::Usage(usage_error)) = error.downcast_ref::<Error>() {
        return Some(usage_error);
    }
    error.source().and_then(find_usage_error)
}

fn find_raw_error_message<'a>(error: &'a (dyn std::error::Error + 'static)) -> Option<&'a [u8]> {
    if let Some(error) = error.downcast_ref::<Error>() {
        if let Some(message) = error.raw_message() {
            return Some(message);
        }
    }
    error.source().and_then(find_raw_error_message)
}

fn usage_exit(error: &UsageError) -> ! {
    let who = progname();
    let mut message = format!("\n{who}: ").into_bytes();
    message.extend_from_slice(error.what_bytes());
    message.extend_from_slice(
        format!(
            "\n\nFor help:\n  {who} --help=usage       usage information\n  \
{who} --help=topic       help on a topic\n  {who} --help=--option    help on an option\n  \
{who} --help             general help and a topic list\n\n"
        )
        .as_bytes(),
    );
    emit_logger_error(message);
    std::process::exit(2);
}

fn missing_input_usage_error() -> UsageError {
    UsageError::new("an input file name is required")
}

/// `QPDFJob::checkConfiguration` raises this usage error whenever a route that
/// writes output has no output file name (`libqpdf/QPDFJob.cc:591-593`).
fn missing_output_usage_error() -> UsageError {
    UsageError::new("an output file name is required; use - for standard output")
}

fn no_output_file_for_inspection_error() -> UsageError {
    UsageError::new("no output file may be given for this option")
}

fn reject_empty_inspection_output(input: Option<&Path>) -> CliResult<()> {
    if input.is_some() {
        return Err(no_output_file_for_inspection_error().into());
    }
    Ok(())
}

fn new_cli_job(suppress_warnings: bool) -> Job {
    let mut job = Job::new();
    job.set_logger(cli_logger());
    job.set_message_prefix(progname());
    job.set_suppress_warnings(suppress_warnings);
    job
}

fn run_command(command: Commands) -> CliResult<()> {
    match command {
        Commands::Check(cmd) => run_check(
            Some(cmd.input),
            cmd.repair,
            &cmd.password,
            false,
            false,
            false,
        ),
        Commands::CheckLinearization(cmd) => {
            run_check_linearization(cmd.input, false, &PasswordArgs::default(), false)
        }
        Commands::Pages(cmd) => {
            if cmd.show_npages {
                run_show_npages(cmd.input, cmd.repair, &cmd.password, false)
            } else {
                run_show_pages(cmd.input, cmd.repair, &cmd.password, false)
            }
        }
        Commands::Qdf(cmd) => run_qdf(
            Some(cmd.input),
            Some(cmd.output),
            cmd.repair,
            &cmd.password,
            cmd.preserve_unreferenced,
        ),
        Commands::QdfFix(cmd) => run_qdf_fix(&cmd.input, &cmd.output),
        Commands::FixQdf(cmd) => std::process::exit(run_fix_qdf(&cmd.args, &progname())),
        Commands::ZlibFlate(cmd) => {
            let whoami = progname();
            let usage_name = format!("{whoami} zlib-flate");
            run_zlib_flate(&cmd.modes, &whoami, &usage_name)
        }
        Commands::ShowEncryption(cmd) => {
            // The native subcommand has no `--show-encryption-key` flag of its
            // own (the dedicated `show-encryption-key` subcommand covers that
            // need); only the qpdf-argv-compatible top-level `--show-encryption`
            // flag combines with `--show-encryption-key`.
            run_show_encryption(cmd.input, cmd.repair, &cmd.password)
        }
        Commands::IsEncrypted(cmd) => {
            let password = PasswordArgs {
                recovery: cmd.recovery,
                ..PasswordArgs::default()
            };
            run_is_encrypted(&cmd.input, cmd.repair, &password, false)
        }
        Commands::RequiresPassword(cmd) => {
            run_requires_password(&cmd.input, cmd.repair, &cmd.password, false)
        }
        Commands::ShowEncryptionKey(cmd) => {
            run_show_encryption_key(&cmd.input, cmd.repair, &cmd.password)
        }
    }
}

/// `flpdf check FILE`: the flpdf-native subcommand. This has no qpdf argv
/// counterpart -- qpdf has no subcommand grammar -- so it is not part of the
/// top-level `--check` inspection dispatch and keeps its own standalone
/// document-open/run sequence rather than routing through
/// [`run_combined_top_level_inspection`].
#[allow(clippy::too_many_arguments)]
fn run_check(
    input: Option<PathBuf>,
    repair: bool,
    password: &PasswordArgs,
    no_warn: bool,
    show_encryption_key: bool,
    empty: bool,
) -> CliResult<()> {
    let mut job = new_cli_job(no_warn);
    job.set_show_encryption_key(show_encryption_key);
    {
        let mut configuration = job.config();
        configuration.check();
    }
    if empty {
        reject_empty_inspection_output(input.as_deref())?;
        job.config().empty_input()?;
    } else {
        let input = input.ok_or_else(missing_input_usage_error)?;
        let input_options = pdf_open_options(repair, password)?;
        job.set_input_file(input)?;
        job.set_password(input_options.password);
        job.set_password_mode(password.password_mode.into());
        job.set_password_is_hex_key(password.password_is_hex_key);
        job.set_suppress_password_recovery(password.suppress_password_recovery);
        job.set_suppress_recovery(password.recovery.suppress_recovery);
        job.set_ignore_xref_streams(password.recovery.ignore_xref_streams);
    }
    finish_job_exit_status(job.run()?)
}

/// `flpdf check-linearization FILE`: the flpdf-native subcommand
/// counterpart of `run_check` above -- same qpdf-grammar-free scope.
fn run_check_linearization(
    input: PathBuf,
    repair: bool,
    password: &PasswordArgs,
    no_warn: bool,
) -> CliResult<()> {
    let mut job = new_cli_job(no_warn);
    {
        let mut configuration = job.config();
        configuration.check_linearization();
    }
    let input_options = pdf_open_options(repair, password)?;
    job.set_password(input_options.password);
    job.set_password_mode(password.password_mode.into());
    job.set_password_is_hex_key(password.password_is_hex_key);
    job.set_suppress_password_recovery(password.suppress_password_recovery);
    job.set_suppress_recovery(password.recovery.suppress_recovery);
    job.set_ignore_xref_streams(password.recovery.ignore_xref_streams);
    job.set_input_file(input)?;
    finish_job_exit_status(job.run()?)
}

// ===========================================================================
// Page operations: --pages / --rotate / --split-pages /
// --collate plumbing.
//
// qpdf observation basis (/usr/bin/qpdf 11.9.0):
//   - `qpdf --help=page-selection` documents the
//     `--pages [--file=]f [--password=p] [range] [...] -- out` segment, the
//     `.` shorthand for the primary input, and `--collate=n`.
//   - `qpdf in.pdf --pages . 2-3 -- --rotate=+90:1 out.pdf` rotates the FIRST
//     EXTRACTED page (verified: source page 2's object got /Rotate 90, source
//     page 3 stayed /Rotate 0) — so --rotate ranges index OUTPUT page numbers.
//   - `qpdf --split-pages=2 in.pdf out.pdf` writes `out-1-2.pdf`,`out-3-3.pdf`.
//   - `--collate` / `--rotate` / `--split-pages` without `--pages` exit 0 in
//     qpdf; flpdf matches (rotate applies to the source doc, collate no-op,
//     split operates on the rewritten bytes).
// ===========================================================================

// ===========================================================================
// --overlay / --underlay segment parser
//
// qpdf 11.9.0 grammar (--help=overlay-underlay):
//   {--overlay|--underlay} [--file=]FILE [--password=PW]
//       [--to=RANGE] [--from=RANGE] [--repeat=RANGE] --
//
// qpdf defaults (observed, NOT encoded here — deferral to .16.4):
//   --from=1-z, --to=1-z, --repeat="" (no repeat; surplus dest pages blank).
//   The task instruction note "default --repeat=z" contradicts qpdf observation
//   and is intentionally NOT adopted. Unspecified options stay None here; the
//   default interpretation is applied in .16.4.
// ===========================================================================

struct PreprocessedArgs {
    residual_args: Vec<OsString>,
    raw_overrides: RawCliOverrides,
}

#[derive(Debug, Default)]
struct RawCliOverrides {
    password: Option<Vec<u8>>,
    password_file_is_last: bool,
}

/// Named-segment callbacks for the native subcommand parse.
///
/// qpdf has no subcommands, so its named argument groups (`--pages`,
/// `--encrypt`, `--overlay`, ...) only exist in the top-level qpdf form that
/// [`run_qpdf_job`] handles. No native subcommand consumes them, so the
/// native parse rejects a group instead of silently dropping it.
#[derive(Default)]
struct QpdfSegmentHandler;

impl arg_parser::SegmentHandler for QpdfSegmentHandler {
    // qpdf-deviation: native subcommands have no qpdf counterpart.
    fn begin(&mut self, _kind: arg_parser::SegmentKind, option: &str) -> CliResult<()> {
        Err(format!(
            "--{option} can only be used in the top-level qpdf form, not with a subcommand"
        )
        .into())
    }

    // cov:ignore-start: begin() rejects every segment, so the parser never
    // reaches a segment's tokens, end, or terminator check.
    fn token(
        &mut self,
        _kind: arg_parser::SegmentKind,
        _original: &arg_parser::RawArg,
        _canonical: &arg_parser::RawArg,
    ) -> CliResult<()> {
        Ok(())
    }

    fn end(&mut self, _kind: arg_parser::SegmentKind) -> CliResult<()> {
        Ok(())
    }

    fn missing_terminator(
        &mut self,
        _kind: arg_parser::SegmentKind,
        option: &str,
    ) -> Box<dyn std::error::Error> {
        UsageError::new(format!("missing -- at end of {option} options")).into()
    }
    // cov:ignore-end
}

#[cfg(test)]
fn parse_test_args(args: Vec<String>) -> CliResult<arg_parser::ParsedArgs> {
    let has_program = args.first().is_some_and(|arg| !arg.starts_with('-'));
    let mut parser_args = args;
    if !has_program {
        parser_args.insert(0, "flpdf".to_owned());
    }
    let mut parsed = arg_parser::ArgParser::from_command(cli_command()).parse(parser_args)?;
    if !has_program {
        parsed.residual_args.remove(0);
    }
    Ok(parsed)
}

#[cfg(test)]
fn rewrite_qpdf_single_dash(args: Vec<String>) -> Vec<String> {
    parse_test_args(args)
        .expect("test argv should parse")
        .residual_args
        .into_iter()
        .map(|arg| arg.into_string().expect("test argv must be UTF-8"))
        .collect()
}

#[cfg(test)]
fn normalize_qpdf_bare_equals(args: Vec<String>) -> Vec<String> {
    rewrite_qpdf_single_dash(args)
}

#[cfg(test)]
fn extract_attachment_groups(args: Vec<String>) -> CliResult<(Vec<String>, Vec<Vec<String>>)> {
    let parsed = parse_test_args(args)?;
    let groups = parsed
        .named_segments
        .into_iter()
        .filter(|segment| segment.option == "add-attachment")
        .map(|segment| {
            segment
                .tokens
                .into_iter()
                .map(|token| token.into_string().expect("test argv must be UTF-8"))
                .collect()
        })
        .collect();
    let residual_args = parsed
        .residual_args
        .into_iter()
        .map(|arg| arg.into_string().expect("test argv must be UTF-8"))
        .collect();
    Ok((residual_args, groups))
}

fn run_qdf(
    input: Option<PathBuf>,
    output: Option<PathBuf>,
    repair: bool,
    password: &PasswordArgs,
    preserve_unreferenced: bool,
) -> CliResult<()> {
    let input = input.ok_or_else(missing_input_usage_error)?;
    let output = output.ok_or_else(missing_output_usage_error)?;
    reject_same_job_output(&input, &output)?;
    // qpdf's qdf command is the ordinary QPDFJob writer with qdf mode set;
    // keep this alias on the same create/write lifecycle as top-level `--qdf`
    // instead of opening a Pdf and bypassing the Job boundary.
    let options = WriterOptions {
        qdf: true,
        preserve_unreferenced_objects: preserve_unreferenced,
        ..WriterOptions::default()
    };
    let mut job = new_cli_job(false);
    job.set_input_name_bytes(path_description(&input));
    job.set_output_file(output)?;
    job.set_suppress_recovery(password.recovery.suppress_recovery);
    job.set_ignore_xref_streams(password.recovery.ignore_xref_streams);
    job.set_password_mode(password.password_mode.into());
    job.set_password_is_hex_key(password.password_is_hex_key);
    job.set_suppress_password_recovery(password.suppress_password_recovery);
    job.set_linearization(false, None);
    job.set_input_file(input)?;
    job.set_password(pdf_open_options(repair, password)?.password);
    job.set_writer_configuration(writer_configuration_unnormalized(&options, false, None)?);
    finish_job_exit_status(job.run()?)
}

/// `qdf-fix` (qpdf `fix-qdf` equivalent): repair stream `/Length`, xref
/// offsets, `/Size` and `startxref` in a hand-edited QDF file.
///
/// fix_qdf is byte-level: it must operate on the raw file bytes and must
/// NOT reparse/reformat the document, so this reads with `std::fs::read`
/// (not `open_pdf`) and writes the repaired bytes verbatim. No password /
/// no `Pdf` open.
fn run_qdf_fix(input: &std::path::Path, output: &std::path::Path) -> CliResult<()> {
    let bytes = std::fs::read(input)?;
    let mut fixed = Vec::new();
    fix_qdf_to(&arg_parser::os_bytes(input.as_os_str()), &bytes, &mut fixed)?;
    std::fs::write(output, fixed)?;
    Ok(())
}

fn is_fix_qdf_program(program: &OsStr) -> bool {
    Path::new(program)
        .file_name()
        .is_some_and(|name| name == OsStr::new("fix-qdf") || name == OsStr::new("fix-qdf.exe"))
}

fn fix_qdf_usage(whoami: &str) {
    emit_logger_error(format!(
        "Usage: {whoami} [infilename [outfilename]]\n\
infilename defaults to standard input\n\
outfilename defaults to standard output\n"
    ));
}

/// qpdf's `fix-qdf` `realmain` (`qpdf/fix-qdf.cc`): `[infilename
/// [outfilename]]`, reading standard input and writing standard output when
/// they are omitted. Returns the exit status.
fn run_fix_qdf(args: &[OsString], whoami: &str) -> i32 {
    let mut filename: Option<&OsString> = None;
    let mut outfilename: Option<&OsString> = None;
    // qpdf's usage() prints and returns, so the tool then reads standard
    // input like a call without arguments.
    if args.len() > 2 {
        fix_qdf_usage(whoami);
    } else if args.first().is_some_and(|arg| arg == "--version") {
        emit_logger_info(format!(
            "{whoami} from qpdf version {}\n",
            flpdf::qpdf_version()
        ));
        return 0;
    } else if args.first().is_some_and(|arg| arg == "--help") {
        fix_qdf_usage(whoami);
    } else if let Some(first) = args.first() {
        filename = Some(first);
        outfilename = args.get(1);
    }
    let result = (|| -> flpdf::Result<()> {
        let (name, input) = match filename {
            None => {
                let mut input = Vec::new();
                std::io::stdin().lock().read_to_end(&mut input)?;
                (b"standard input".to_vec(), input)
            }
            Some(path) => {
                let input = std::fs::read(path).map_err(|source| flpdf::Error::FileIo {
                    operation: "open",
                    path: path.into(),
                    source,
                })?;
                (arg_parser::os_bytes(path), input)
            }
        };
        match outfilename {
            Some(path) => {
                let file = std::fs::File::create(path).map_err(|source| flpdf::Error::FileIo {
                    operation: "open",
                    path: path.into(),
                    source,
                })?;
                let mut out = CxxFilebuf::new(file);
                let fixed = flpdf::fix_qdf_to(&name, &input, &mut out);
                // qpdf's error paths end with exit(), which never destroys
                // the std::ofstream, so its unflushed buffer is lost.
                if fixed.is_ok() {
                    out.flush()?;
                }
                fixed
            }
            None => {
                let stdout = std::io::stdout();
                let mut out = stdout.lock();
                let fixed = flpdf::fix_qdf_to(&name, &input, &mut out);
                out.flush()?;
                fixed
            }
        }
    })();
    match result {
        Ok(()) => 0,
        // QdfFixer::fatal prints its diagnostic without the program name.
        Err(flpdf::Error::SystemBytes(message)) => {
            let mut message = message;
            message.push(b'\n');
            emit_logger_error(message);
            2
        }
        Err(error) => {
            emit_logger_error(format!("{whoami}: error: {error}\n"));
            2
        }
    }
}

/// The buffering of libstdc++'s `std::basic_filebuf` with its default
/// `BUFSIZ` buffer, which decides which bytes of a `std::ofstream` reach the
/// file before qpdf calls `exit()` (`basic_filebuf::xsputn` / `overflow`):
/// a write that does not fit in the rest of the put area goes to the file
/// together with the buffered bytes. Each `write` call is one `sputn`.
struct CxxFilebuf<W: Write> {
    inner: W,
    buffer: Vec<u8>,
}

impl<W: Write> CxxFilebuf<W> {
    /// `BUFSIZ` minus the byte `overflow` keeps for its argument.
    const PUT_AREA: usize = 8191;

    fn new(inner: W) -> Self {
        Self {
            inner,
            buffer: Vec::new(),
        }
    }
}

impl<W: Write> Write for CxxFilebuf<W> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if data.len() >= Self::PUT_AREA - self.buffer.len() {
            // Write the buffered bytes and the new ones directly.
            self.inner.write_all(&self.buffer)?;
            self.inner.write_all(data)?;
            self.buffer.clear();
        } else {
            self.buffer.extend_from_slice(data);
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.write_all(&self.buffer)?;
        self.buffer.clear();
        self.inner.flush()
    }
}

fn is_zlib_flate_program(program: &OsStr) -> bool {
    Path::new(program).file_name().is_some_and(|name| {
        name == OsStr::new("zlib-flate") || name == OsStr::new("zlib-flate.exe")
    })
}

fn zlib_flate_usage(usage_name: &str) -> CliResult<()> {
    emit_logger_error(format!(
        "Usage: {usage_name} {{ -uncompress | -compress[=n] }}\n\
If n is specified with -compress, it is a zlib compression level from\n\
1 to 9 where lower numbers are faster and less compressed and higher\n\
numbers are slower and more compressed\n"
    ));
    Err(Box::new(CliExitError {
        code: ExitCode::Errors,
        message: String::new(),
    }))
}

fn zlib_flate_failure(whoami: &str, error: impl std::fmt::Display) -> CliResult<()> {
    emit_logger_error(format!("{whoami}: {error}\n"));
    Err(Box::new(CliExitError {
        code: ExitCode::Errors,
        message: String::new(),
    }))
}

/// Run qpdf's raw zlib stdin/stdout utility over the canonical Flate pipeline.
fn run_zlib_flate(args: &[OsString], whoami: &str, usage_name: &str) -> CliResult<()> {
    if args.len() == 1 && args[0] == OsStr::new("--version") {
        emit_logger_info(format!(
            "{whoami} from qpdf version {}\n",
            flpdf::qpdf_version()
        ));
        return Ok(());
    }
    if args.len() != 1 {
        return zlib_flate_usage(usage_name);
    }

    let Some(mode) = args[0].to_str() else {
        return zlib_flate_usage(usage_name);
    };
    let (action, compression_level) = match mode {
        "-uncompress" => (FlateAction::Inflate, None),
        "-compress" => (FlateAction::Deflate, None),
        "--_zopfli" => {
            // qpdf 12.4.3 zlib-flate's undocumented test-suite query
            // (`zlib-flate.cc:51-56`).
            emit_logger_info(format!(
                "{}{}\n",
                u8::from(Flate::zopfli_supported()),
                u8::from(Flate::zopfli_enabled())
            ));
            return Ok(());
        }
        value => match value.strip_prefix("-compress=") {
            Some(level) => {
                let level = match qpdf_selector_integer(level) {
                    Ok(level) => level,
                    Err(error) => return zlib_flate_failure(whoami, error),
                };
                (FlateAction::Deflate, Some(level))
            }
            None => return zlib_flate_usage(usage_name),
        },
    };

    if let Err(error) = Flate::zopfli_check_env(None) {
        return zlib_flate_failure(whoami, error);
    }
    let input = std::io::stdin();
    let mut input = input.lock();
    let output = std::io::stdout();
    let mut output = output.lock();
    let mut sink = StdioFile::new("stdout", &mut output);
    let flate_result = match compression_level {
        Some(level) => Flate::new_with_compression_level("flate", &mut sink, action, level),
        None => Flate::new("flate", &mut sink, action),
    };
    let mut flate = match flate_result {
        Ok(flate) => flate,
        // cov:ignore-start: both constructors use a fixed valid output buffer size
        Err(error) => return zlib_flate_failure(whoami, error),
        // cov:ignore-end
    };
    let warned = std::rc::Rc::new(std::cell::Cell::new(false));
    let warned_for_callback = std::rc::Rc::clone(&warned);
    let warning_whoami = whoami.to_owned();
    flate.set_warn_callback(move |message, code| {
        warned_for_callback.set(true);
        emit_logger_error(format!(
            "{warning_whoami}: WARNING: zlib code {code}, msg = {message}\n"
        ));
        Ok(())
    });

    let mut buffer = [0u8; 10_000];
    loop {
        let length = match input.read(&mut buffer) {
            Ok(length) => length,
            // cov:ignore-start: integration processes cannot inject a stdin read error
            Err(error) => {
                drop(flate);
                return zlib_flate_failure(whoami, error);
                // cov:ignore-end
            }
        };
        if length == 0 {
            break;
        }
        if let Err(error) = flate.write(&buffer[..length]) {
            drop(flate);
            return zlib_flate_failure(whoami, error);
        }
    }

    let finish = flate.finish();
    drop(flate);
    // cov:ignore-start: closed stdout/flush failure is owned by the host process boundary
    if let Err(error) = finish {
        return zlib_flate_failure(whoami, error);
    }
    // cov:ignore-end
    if warned.get() {
        return Err(Box::new(CliExitError {
            code: ExitCode::Warnings,
            message: String::new(),
        }));
    }
    Ok(())
}

/// Reject a job whose main input and output resolve to the same file
/// (qpdf's `QUtil::same_file` guard in `checkConfiguration()`,
/// `QPDFJob.cc:627-630`). Keep qpdf's `--replace-input` guidance because
/// flpdf supports the same escape hatch on the write routes.
///
/// This is a job-wide guard, not one scoped to `--json-input`/
/// `--update-from-json`: qpdf's check is unconditional, and an ordinary
/// `flpdf in.pdf in.pdf` write is just as destructive (the canonical
/// writer reads from `input` while truncating `output`) as the JSON case
/// that surfaced the gap.
fn reject_same_job_output(input: &Path, output: &Path) -> CliResult<()> {
    reject_same_file(
        input,
        output,
        "input file and output file are the same; use --replace-input to intentionally overwrite the input file",
        "output",
    )
}

fn reject_same_file(
    input: &Path,
    output: &Path,
    same_file_message: &str,
    inspect_label: &str,
) -> CliResult<()> {
    match std::fs::metadata(output) {
        Ok(_) => {
            // This is only a non-destructive hint: if inspecting the input
            // fails, the real input open below owns its path-specific error.
            // Output metadata failures remain fail-closed in the next arm.
            if qpdf_same_file(input, output) {
                return Err(UsageError::new(same_file_message).into());
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "unable to inspect {inspect_label} file {}: {error}",
                output.display()
            )
            .into())
        }
    }
    Ok(())
}

/// qpdf's `QUtil::string_to_int` uses `strtoll`: it accepts a signed decimal
/// prefix and returns zero when no digits are present. Used by
/// `--compress=N`/`-compress=N` (`run_zlib_flate`) and `--compression-level`
/// (`parse_compression_level`).
fn qpdf_selector_integer(value: &str) -> CliResult<i32> {
    let original = value;
    let value = value.trim_start_matches(|character| {
        matches!(
            character,
            ' ' | '\n' | '\r' | '\t' | '\u{000c}' | '\u{000b}'
        )
    });
    let digits_start = usize::from(matches!(value.as_bytes().first(), Some(b'+') | Some(b'-')));
    let digits_end = digits_start
        + value[digits_start..]
            .bytes()
            .take_while(u8::is_ascii_digit)
            .count();
    if digits_end == digits_start {
        return Ok(0);
    }
    let prefix = &value[..digits_end];
    let parsed = prefix.parse::<i128>().map_err(|_| {
        UsageError::new(format!(
            "overflow/underflow converting {original} to 64-bit integer"
        ))
    })?;
    if !(i128::from(i64::MIN)..=i128::from(i64::MAX)).contains(&parsed) {
        return Err(UsageError::new(format!(
            "overflow/underflow converting {original} to 64-bit integer"
        ))
        .into());
    }
    let parsed = parsed as i64;
    Ok(i32::try_from(parsed).map_err(|_| {
        UsageError::new(format!(
            "integer out of range converting {parsed} from a 8-byte signed type to a 4-byte signed type"
        ))
    })?)
}

/// `flpdf pages FILE --show-npages`: the flpdf-native spelling for qpdf's
/// `--show-npages` inspection, dispatched through the configured Job.
fn run_show_npages(
    input: PathBuf,
    repair: bool,
    password: &PasswordArgs,
    suppress_warnings: bool,
) -> CliResult<()> {
    let mut job = new_cli_job(suppress_warnings);
    {
        let mut configuration = job.config();
        configuration.show_npages();
    }
    let input_options = pdf_open_options(repair, password)?;
    job.set_password(input_options.password);
    job.set_password_mode(password.password_mode.into());
    job.set_password_is_hex_key(password.password_is_hex_key);
    job.set_suppress_password_recovery(password.suppress_password_recovery);
    job.set_suppress_recovery(password.recovery.suppress_recovery);
    job.set_ignore_xref_streams(password.recovery.ignore_xref_streams);
    job.set_input_file(input)?;
    finish_job_exit_status(job.run()?)
}

/// `flpdf pages FILE` (default, without `--show-npages`): the flpdf-native
/// spelling for qpdf's `--show-pages` inspection, dispatched through the
/// configured Job.
fn run_show_pages(
    input: PathBuf,
    repair: bool,
    password: &PasswordArgs,
    suppress_warnings: bool,
) -> CliResult<()> {
    let mut job = new_cli_job(suppress_warnings);
    {
        let mut configuration = job.config();
        configuration.show_pages();
    }
    let input_options = pdf_open_options(repair, password)?;
    job.set_password(input_options.password);
    job.set_password_mode(password.password_mode.into());
    job.set_password_is_hex_key(password.password_is_hex_key);
    job.set_suppress_password_recovery(password.suppress_password_recovery);
    job.set_suppress_recovery(password.recovery.suppress_recovery);
    job.set_ignore_xref_streams(password.recovery.ignore_xref_streams);
    job.set_input_file(input)?;
    finish_job_exit_status(job.run()?)
}

// ---------------------------------------------------------------------------
// Encryption inspection subcommands
//
// qpdf exit-code semantics for these subcommands, from
// qpdf/include/qpdf/Constants.h `enum qpdf_exit_code_e`:
//   qpdf_exit_success           = 0
//   qpdf_exit_error             = 2
//   qpdf_exit_is_not_encrypted  = 2   (--is-encrypted / --requires-password)
//   qpdf_exit_correct_password  = 3   (--requires-password)
// and the qpdf manual "Exit Status" / option tables:
//   https://qpdf.readthedocs.io/en/stable/cli.html
//
// The layer-1 `ExitCode` enum is generic (Ok=0, Errors=2, Warnings=3); these
// subcommands reuse the numeric values 2 and 3 with subcommand-specific
// MEANINGS (not "errors"/"warnings"), documented at each construction site.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
enum EncryptionStatusQuery {
    IsEncrypted,
    RequiresPassword,
}

fn is_bad_password_error(error: &flpdf::Error) -> bool {
    let source = error.open_failure().map_or(error, |(source, _)| source);
    matches!(
        source,
        flpdf::Error::Encrypted(flpdf::EncryptedError::BadPassword)
    ) || matches!(source, flpdf::Error::Exc(error)
            if error.get_error_code() == flpdf::ErrorCode::Password)
}

/// Run qpdf's `QPDFJob::createQPDF` → encryption-status early-return route.
///
/// `Job::run` owns this dispatch in qpdf (`QPDFJob.cc:428-456,535-557`):
/// it opens the primary with job recovery/password policy, records the raw
/// encryption status, and returns qpdf's status code without entering the
/// ordinary writer path.
fn run_encryption_status_query(
    input: Option<&Path>,
    empty_input: bool,
    query: EncryptionStatusQuery,
    repair: bool,
    password: &PasswordArgs,
    suppress_warnings: bool,
) -> CliResult<()> {
    let mut job = new_cli_job(suppress_warnings);
    job.set_suppress_recovery(password.recovery.suppress_recovery);
    job.set_ignore_xref_streams(password.recovery.ignore_xref_streams);
    job.set_password_mode(password.password_mode.into());
    job.set_password_is_hex_key(password.password_is_hex_key);
    job.set_suppress_password_recovery(password.suppress_password_recovery);

    if empty_input {
        job.config().empty_input()?;
    } else {
        let input = input.ok_or_else(missing_input_usage_error)?;
        job.set_input_file(input.to_path_buf())?;
        // Reuse the CLI parser for raw password bytes and first-line file
        // semantics. The Job then owns the open using its configured recovery
        // policy, as qpdf's processFile boundary does.
        let input_options = pdf_open_options(repair, password)?;
        job.set_password(input_options.password);
    }

    {
        let mut configuration = job.config();
        match query {
            EncryptionStatusQuery::IsEncrypted => {
                configuration.is_encrypted();
            }
            EncryptionStatusQuery::RequiresPassword => {
                configuration.requires_password();
            }
        }
    }
    finish_job_exit_status(job.run()?)
}

/// `is-encrypted FILE`: exit 0 if encrypted, exit 2 if not.
///
/// qpdf `--is-encrypted` (qpdf manual): exit 0 = encrypted, exit 2 = not
/// encrypted (`qpdf_exit_is_not_encrypted = 2`). No required stdout. A
/// supplied password is still forwarded because qpdf passes its configured
/// password to `processFile`; it does not change the classification of an
/// encrypted input, but password-file parsing and diagnostics remain visible.
fn run_is_encrypted(
    input: &Path,
    repair: bool,
    password: &PasswordArgs,
    suppress_warnings: bool,
) -> CliResult<()> {
    run_encryption_status_query(
        Some(input),
        false,
        EncryptionStatusQuery::IsEncrypted,
        repair,
        password,
        suppress_warnings,
    )
}

/// `requires-password FILE [--password ...]`: qpdf `--requires-password`.
///
/// Exit codes (qpdf manual + Constants.h):
///   2 = not encrypted              (qpdf_exit_is_not_encrypted)
///   3 = encrypted, supplied/empty password opens it
///       (qpdf_exit_correct_password — no further password required)
///   0 = encrypted, a password other than the one supplied is required
///
/// Weak-crypto (RC4 / R=5) files are answered purely on the password, matching
/// qpdf: a correct password yields 3 and a wrong/absent one yields 0, with no
/// `--allow-weak-crypto` opt-in required.
fn run_requires_password(
    input: &Path,
    repair: bool,
    password: &PasswordArgs,
    suppress_warnings: bool,
) -> CliResult<()> {
    run_encryption_status_query(
        Some(input),
        false,
        EncryptionStatusQuery::RequiresPassword,
        repair,
        password,
        suppress_warnings,
    )
}

/// `show-encryption-key FILE [--password ...]`: qpdf `--show-encryption-key`.
///
/// Authenticate, then print the derived file encryption key as lowercase
/// hex. Not encrypted or wrong password → error (exit 2), matching qpdf
/// (which errors when it cannot derive the key). Weak-crypto (RC4 / R=5) files
/// are inspectable with the correct password and no `--allow-weak-crypto`,
/// matching qpdf's read-only treatment (see [`open_pdf_for_inspection`]).
fn run_show_encryption_key(
    input: &PathBuf,
    repair: bool,
    password: &PasswordArgs,
) -> CliResult<()> {
    let pdf = open_pdf_for_inspection(input, repair, password)?;
    match pdf.encryption_file_key() {
        Some(key) => {
            logger_info(format!("{}\n", hex_lower(&key)))?;
            finish_operation_warnings(&pdf)
        }
        None if pdf.is_encrypted() => Err("invalid password".into()),
        None => Err("file is not encrypted; no encryption key to show".into()),
    }
}

/// `flpdf show-encryption FILE`: the flpdf-native spelling for qpdf's
/// `--show-encryption` inspection, dispatched through the configured Job.
fn run_show_encryption(input: PathBuf, repair: bool, password: &PasswordArgs) -> CliResult<()> {
    let mut job = new_cli_job(false);
    {
        let mut configuration = job.config();
        configuration.show_encryption();
    }
    let input_options = pdf_open_options(repair, password)?;
    job.set_password(input_options.password);
    job.set_password_mode(password.password_mode.into());
    job.set_password_is_hex_key(password.password_is_hex_key);
    job.set_suppress_password_recovery(password.suppress_password_recovery);
    job.set_suppress_recovery(password.recovery.suppress_recovery);
    job.set_ignore_xref_streams(password.recovery.ignore_xref_streams);
    job.set_input_file(input)?;
    finish_job_exit_status(job.run()?)
}

/// Lowercase hex encoding (qpdf `--show-encryption-key` format).
fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Open for the read-only encryption inspections (`show-encryption`,
/// `show-encryption-key`).
///
/// qpdf treats these as read-only inspections rather than a write policy: it
/// derives and prints the key / encryption block for a weak file with the
/// correct password and emits no weak-crypto warning (verified qpdf 11.9.0).
/// A wrong password retains qpdf's parsed encryption state so show-encryption
/// can report it rather than failing before the report.
fn open_pdf_for_inspection(
    input: &PathBuf,
    repair: bool,
    password: &PasswordArgs,
) -> CliResult<Pdf<BufReader<File>>> {
    let file = File::open(input).map_err(|error| open_error_with_file(input, error.into()))?;
    open_pdf_file_impl(input, file, repair, password, false, true)
}

fn open_pdf_file_impl(
    input: &Path,
    file: File,
    repair: bool,
    password: &PasswordArgs,
    suppress_warnings: bool,
    encryption_inspection: bool,
) -> CliResult<Pdf<BufReader<File>>> {
    let mut options = pdf_open_options(repair, password)?;
    if suppress_warnings {
        options.suppress_warnings = true;
    }
    let mut job = Job::new();
    job.set_logger(cli_logger());
    job.set_message_prefix(progname());
    job.set_suppress_warnings(suppress_warnings);
    let pdf = if encryption_inspection {
        job.open_for_encryption_inspection_with_description(
            BufReader::new(file),
            path_description(input),
            options,
        )
    } else {
        job.open_with_description(BufReader::new(file), path_description(input), options)
    }
    .map_err(|error| error_with_file(input, actionable_password_error(error)))?;
    Ok(pdf)
}

fn pdf_open_options(repair: bool, password: &PasswordArgs) -> CliResult<PdfOpenOptions> {
    let password_bytes = if let Some(password) = password.password_bytes() {
        password
    } else if let Some(path) = &password.password_file {
        read_password_file(path)?
    } else {
        Vec::new()
    };

    Ok(pdf_open_options_with_password_bytes(
        repair,
        password,
        password_bytes,
    ))
}

/// Read qpdf's `--password-file` value as raw bytes.
///
/// qpdf 11.9.0 calls `QUtil::read_lines_from_file` and uses only `lines.front()`
/// (`QUtil.cc:1231-1286`, `QPDFJob_config.cc:661-679`). The line reader splits
/// on `\n`, removes only a preceding `\r`, retains arbitrary non-UTF-8 bytes,
/// and does not create an extra line for a final newline. qpdf also treats
/// `-` as stdin and warns about every line after the first; that warning is a
/// configuration diagnostic, so it is emitted even for `--no-warn`.
fn read_password_file(path: &Path) -> CliResult<Vec<u8>> {
    let open_usage_error = |error: std::io::Error| {
        let mut message = b"open ".to_vec();
        message.extend_from_slice(&path_description(path));
        message.extend_from_slice(b": ");
        message.extend_from_slice(qpdf_open_io_error_message(&error).as_bytes());
        Box::new(UsageError::new(message)) as Box<dyn std::error::Error>
    };
    let bytes = if path == Path::new("-") {
        let mut bytes = Vec::new();
        std::io::stdin()
            .read_to_end(&mut bytes)
            .map_err(open_usage_error)?;
        bytes
    } else {
        // qpdf's `QUtil::read_lines_from_file(char const*)` opens with
        // `safe_fopen` and only reads afterward (`libqpdf/QUtil.cc:1231-1239`).
        // `fopen(..., "rb")` on a directory succeeds on Unix; the failure
        // surfaces only on the first `fread`, which reports a fixed,
        // path-less message with no `open <path>:` prefix
        // (`read_char_from_FILE`, `QUtil.cc:1217-1228`: `ferror(f)` throws
        // `std::runtime_error("failure reading character from file")`).
        // `std::fs::File::open` mirrors that same open/read split on Unix, so
        // the two stages are kept separate here instead of using
        // `std::fs::read`, which would blame the read-stage failure on
        // `open_usage_error`.
        let mut file = File::open(path).map_err(open_usage_error)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(|_error| {
            Box::new(UsageError::new("failure reading character from file"))
                as Box<dyn std::error::Error>
        })?;
        bytes
    };

    let first_newline = bytes.iter().position(|&byte| byte == b'\n');
    let first_line_len = first_newline.unwrap_or(bytes.len());
    let mut first_line = bytes[..first_line_len].to_vec();
    if first_line.ends_with(b"\r") {
        first_line.pop();
    }
    if first_newline.is_some_and(|index| index + 1 < bytes.len()) {
        emit_logger_error(format!(
            "{}: WARNING: all but the first line of the password file are ignored\n",
            progname()
        ));
    }
    Ok(first_line)
}

fn pdf_open_options_with_password_bytes(
    repair: bool,
    password: &PasswordArgs,
    password_bytes: Vec<u8>,
) -> PdfOpenOptions {
    let recovery = password.recovery;
    PdfOpenOptions {
        // qpdf's recovery permission is enabled on the document by default;
        // --suppress-recovery is the explicit opt-out.
        repair: !recovery.suppress_recovery && (repair || PdfOpenOptions::default().repair),
        ignore_xref_streams: recovery.ignore_xref_streams,
        password: password_bytes,
        password_mode: password.password_mode.into(),
        suppress_password_recovery: password.suppress_password_recovery,
        password_is_hex_key: password.password_is_hex_key,
        verbose: password.verbose,
        message_prefix: progname().into_bytes(),
        ..PdfOpenOptions::default()
    }
}

fn cli_logger() -> Logger {
    static LOGGER: OnceLock<Logger> = OnceLock::new();
    LOGGER.get_or_init(Logger::create).clone()
}

fn logger_info(data: impl AsRef<[u8]>) -> CliResult<()> {
    cli_logger().info(data)?;
    Ok(())
}

fn emit_logger_info(data: impl AsRef<[u8]>) {
    let _ = logger_info(data);
}

fn emit_logger_error(data: impl AsRef<[u8]>) {
    if let Err(error) = cli_logger().error(data) {
        eprintln!("flpdf: unable to write diagnostic: {error}"); // cov:ignore: last-resort path after the standard error sink itself fails
    }
}

#[cfg(unix)]
fn path_description(input: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;

    input.as_os_str().as_bytes().to_vec()
}

#[cfg(not(unix))]
fn path_description(input: &Path) -> Vec<u8> {
    input.to_string_lossy().into_owned().into_bytes()
}

/// Program name used in qpdf-parity diagnostic prefixes.
///
/// Like qpdf's `QUtil::getWhoami(argv[0])` (`qpdf/qpdf.cc`), the name is the
/// final path component of argv[0], with a trailing `.exe` removed.
/// `FLPDF_PROGNAME` overrides it so the qpdf qtest harness shim can
/// present flpdf as `qpdf`, the same override [`run_qpdf_job`] applies.
fn progname() -> String {
    std::env::var("FLPDF_PROGNAME")
        .ok()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| progname_from_argv0(std::env::args_os().next()))
}

/// The argv[0] half of [`progname`]: `flpdf` when the OS passed no argv[0].
fn progname_from_argv0(argv0: Option<OsString>) -> String {
    match argv0 {
        Some(argv0) => {
            String::from_utf8_lossy(flpdf::qutil::get_whoami(&arg_parser::os_bytes(&argv0)))
                .into_owned()
        }
        None => "flpdf".to_string(),
    }
}

/// Finish a successful operation after all requested output has been emitted.
/// qpdf aggregates warnings from both open-time and lazy object resolution.
fn finish_operation_warnings<R: Read + Seek>(pdf: &Pdf<R>) -> CliResult<()> {
    finish_operation_warnings_with_prior(pdf, false)
}

/// Complete the warning boundary while retaining warnings observed in source
/// documents that were merged into a fresh output PDF.
fn finish_operation_warnings_with_prior<R: Read + Seek>(
    pdf: &Pdf<R>,
    prior_warnings: bool,
) -> CliResult<()> {
    finish_warning_state(
        prior_warnings || !pdf.repair_diagnostics().entries().is_empty(),
        pdf.suppress_warnings(),
    )
}

fn finish_job_exit_status(status: JobExitCode) -> CliResult<()> {
    cli_logger().flush()?;
    match status {
        JobExitCode::Success => Ok(()),
        JobExitCode::Error => Err(Box::new(CliExitError {
            code: ExitCode::Errors,
            message: String::new(),
        })),
        JobExitCode::Warning => Err(Box::new(CliExitError {
            code: ExitCode::Warnings,
            message: String::new(),
        })),
    }
}

/// Complete a standalone warning/status boundary after a report-only consumer
/// has recorded its warning state.
///
/// A report-only consumer never writes a PDF, so qpdf's `createsOutput()`
/// (`libqpdf/QPDFJob.cc:528-531`) is false for every route that reaches here
/// and the summary always takes the bare spelling. Routes that do create
/// output complete through `Job::write_qpdf` instead, which queries the
/// job that performed the write.
fn finish_warning_state(has_warnings: bool, no_warn: bool) -> CliResult<()> {
    let mut job = Job::new();
    job.set_logger(cli_logger());
    job.set_message_prefix(progname());
    job.set_suppress_warnings(no_warn);
    if has_warnings {
        job.record_warnings();
    }

    finish_job_exit_status(job.complete_report()?)
}

/// Prefix a fatal post-open error with the input path so main() renders the
/// qpdf shape `<progname>: <file>: <msg>` for path-scoped failures.
///
/// This type-erases the error; do not downcast the result.
fn error_with_file(input: &Path, error: Box<dyn std::error::Error>) -> Box<dyn std::error::Error> {
    let message = qpdf_path_error_message(error.as_ref());
    Box::new(CliPathError {
        path: path_description(input),
        operation: None,
        message,
        source: error,
    })
}

/// Preserve qpdf's `QPDFExc::createWhat` message when the terminal recovery
/// failure has no object or positive offset (`libqpdf/QPDFExc.cc:16-48`). The
/// public `Error::Parse` display includes a Rust-oriented byte prefix, but the
/// CLI path wrapper already supplies the source filename and must not add a
/// second location layer.
fn qpdf_path_error_message(error: &(dyn std::error::Error + 'static)) -> String {
    let Some(flpdf_error) = error.downcast_ref::<flpdf::Error>() else {
        return error.to_string();
    };
    let terminal = flpdf_error
        .open_failure()
        .map_or(flpdf_error, |(source, _)| source);
    match terminal {
        flpdf::Error::Parse { offset: 0, message }
            if message == "unable to find trailer dictionary while recovering damaged file" =>
        {
            message.clone()
        }
        _ => error.to_string(),
    }
}

/// Prefix a fatal input-open error with qpdf's `open ` operation and normalize
/// Rust's platform-specific I/O rendering. This mirrors `QUtil::safe_fopen`
/// (`libqpdf/QUtil.cc:512-515`) and `QPDFSystemError::createWhat`
/// (`libqpdf/QPDFSystemError.cc:13-29`). The path is kept as raw bytes so the
/// CLI preserves non-UTF-8 Unix arguments just as qpdf's `std::string`
/// boundary does.
fn open_error_with_file(
    input: &Path,
    error: Box<dyn std::error::Error>,
) -> Box<dyn std::error::Error> {
    let io_error = error.downcast_ref::<std::io::Error>().or_else(|| {
        match error.downcast_ref::<flpdf::Error>() {
            Some(flpdf::Error::FileIo {
                operation: "open",
                source,
                ..
            }) => Some(source),
            _ => None,
        }
    });
    let Some(io_error) = io_error else {
        return error_with_file(input, error);
    };
    let message = qpdf_open_io_error_message(io_error);
    Box::new(CliPathError {
        path: path_description(input),
        operation: Some("open"),
        message,
        source: error,
    })
}

/// Match qpdf's `QPDFSystemError::createWhat`: use the C-runtime wording and
/// omit Rust's numeric `(os error N)` suffix. qpdf uses the portable
/// not-found wording on every supported host.
fn qpdf_open_io_error_message(error: &std::io::Error) -> String {
    // A real syscall failure on a `strerror`-rendering host already carries
    // exactly the text qpdf prints, so use it rather than the table below.
    // The table keys on `ErrorKind`, which is coarser than `errno`: `EPERM`
    // and `EACCES` share `PermissionDenied` but print "Operation not
    // permitted" and "Permission denied" respectively, and only the raw code
    // tells them apart. The table still covers synthetic errors carrying no
    // `errno`, and every host whose `Display` is not `strerror` -- which is
    // the Windows wording this table exists for.
    #[cfg(unix)]
    if error.raw_os_error().is_some() {
        return strerror_from_display(error);
    }
    let message = match error.kind() {
        std::io::ErrorKind::NotFound => Some("No such file or directory"),
        std::io::ErrorKind::PermissionDenied => Some("Permission denied"),
        std::io::ErrorKind::AlreadyExists => Some("File exists"),
        std::io::ErrorKind::InvalidInput => Some("Invalid argument"),
        std::io::ErrorKind::IsADirectory => Some("Is a directory"),
        std::io::ErrorKind::NotADirectory => Some("Not a directory"),
        _ => None,
    };
    if let Some(message) = message {
        return message.to_owned();
    }
    strerror_from_display(error)
}

/// Render `error` through its own `Display`, less the ` (os error N)` suffix
/// Rust appends and `strerror` does not.
fn strerror_from_display(error: &std::io::Error) -> String {
    let rendered = error.to_string();
    error
        .raw_os_error()
        .and_then(|code| rendered.strip_suffix(&format!(" (os error {code})")))
        .unwrap_or(&rendered)
        .to_owned()
}

fn actionable_password_error(error: flpdf::Error) -> Box<dyn std::error::Error> {
    if is_bad_password_error(&error) {
        return "invalid password".into();
    }
    error.into()
}

// ── Attachment helpers ──────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use flpdf::pipeline::{Pipeline, PipelineHandle, PipelineResult};
    use std::sync::{Arc, Mutex};

    struct ChunkRecordingSink {
        chunks: Arc<Mutex<Vec<Vec<u8>>>>,
    }

    impl Pipeline for ChunkRecordingSink {
        fn identifier(&self) -> &str {
            "chunk recording sink"
        }

        fn write(&mut self, data: &[u8]) -> PipelineResult<()> {
            self.chunks.lock().unwrap().push(data.to_vec());
            Ok(())
        }

        fn finish(&mut self) -> PipelineResult<()> {
            Ok(())
        }
    }

    struct FailingPasswordNoticeSink;

    impl Pipeline for FailingPasswordNoticeSink {
        // cov:ignore-start: the injected failure test only reaches write; the
        // logger does not query the sink identifier.
        fn identifier(&self) -> &str {
            "failing password notice sink"
        }
        // cov:ignore-end

        fn write(&mut self, _data: &[u8]) -> PipelineResult<()> {
            Err(flpdf::PipelineError::runtime(
                "password notice sink failure",
            ))
        }

        // cov:ignore-start: the injected failure test aborts during write.
        fn finish(&mut self) -> PipelineResult<()> {
            Ok(())
        }
        // cov:ignore-end
    }

    #[test]
    fn direct_password_notice_logging_propagates_info_sink_failure() {
        let logger = Logger::create();
        logger.set_info(Some(PipelineHandle::new(FailingPasswordNoticeSink)));

        let error =
            emit_password_write_notices(&logger, "flpdf", [PasswordWriteNotice::Info], true)
                .expect_err("direct CLI password notice logging must be fallible");
        assert_eq!(error.to_string(), "password notice sink failure");
    }

    #[test]
    fn direct_password_notice_logging_propagates_warning_sink_failure() {
        let logger = Logger::create();
        logger.set_error(Some(PipelineHandle::new(FailingPasswordNoticeSink)));

        let error =
            emit_password_write_notices(&logger, "flpdf", [PasswordWriteNotice::Warning], true)
                .expect_err("direct CLI warning logging must be fallible");
        assert_eq!(error.to_string(), "password notice sink failure");
    }

    #[test]
    fn direct_password_notice_logging_routes_warning_to_error_sink() {
        let chunks = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let logger = Logger::create();
        logger.set_error(Some(PipelineHandle::new(ChunkRecordingSink {
            chunks: Arc::clone(&chunks),
        })));

        emit_password_write_notices(&logger, "flpdf", [PasswordWriteNotice::Warning], true)
            .expect("warning notice must be written to the error sink");
        assert_eq!(
            chunks.lock().unwrap().concat(),
            b"flpdf: WARNING: supplied password looks like a Unicode password with characters not allowed in passwords for 40-bit and 128-bit encryption; most readers will not be able to open this file with the supplied password. (Use --password-mode=bytes to suppress this warning and use the password anyway.)\n"
        );
    }

    #[test]
    fn progname_from_argv0_takes_the_last_path_component() {
        assert_eq!(
            progname_from_argv0(Some(OsString::from("/usr/local/bin/myname"))),
            "myname"
        );
        assert_eq!(progname_from_argv0(Some(OsString::from("flpdf"))), "flpdf");
        assert_eq!(progname_from_argv0(None), "flpdf");
    }

    fn strs(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn os_strs(v: &[&str]) -> Vec<OsString> {
        v.iter().map(|s| OsString::from(*s)).collect()
    }

    #[test]
    fn preprocess_qpdf_args_keeps_raw_subcommand_password_for_clap_override() {
        let directory = tempfile::tempdir().expect("create argument-file directory");
        let path = directory.path().join("args");
        std::fs::write(&path, b"--password=top-\xff\ninput.pdf\n").expect("write argument file");
        let preprocessed = preprocess_qpdf_args(vec![
            OsString::from("flpdf"),
            OsString::from("check"),
            OsString::from(format!("@{}", path.display())),
        ])
        .expect("qpdf preprocessing should preserve raw password bytes");
        let expected = b"top-\xff".to_vec();
        assert_eq!(
            preprocessed.raw_overrides.password.as_deref(),
            Some(expected.as_slice())
        );

        let mut args = cli_parse_from(preprocessed.residual_args);
        apply_raw_overrides(&mut args, preprocessed.raw_overrides);
        let Some(Commands::Check(command)) = args.command else {
            panic!("expected the check subcommand");
        };
        assert_eq!(command.password.password_bytes(), Some(expected));
    }

    #[test]
    fn raw_password_override_reaches_pdf_open_options_without_projection() {
        let mut password = PasswordArgs {
            password: Some(OsString::from("replacement")),
            ..PasswordArgs::default()
        };
        password.raw_password = Some(b"raw-\xff".to_vec());

        let options = pdf_open_options(false, &password).expect("password options should build");
        assert_eq!(options.password, b"raw-\xff");
    }

    #[test]
    fn native_subcommands_reject_qpdf_named_groups() {
        for option in [
            "--pages",
            "--encrypt",
            "--overlay",
            "--underlay",
            "--add-attachment",
            "--copy-attachments-from",
            "--set-page-labels",
        ] {
            let error = match preprocess_qpdf_args(strs(&[
                "flpdf", "check", option, "a.pdf", "--", "in.pdf",
            ])) {
                Ok(_) => panic!("{option} must be rejected with a subcommand"),
                Err(error) => error,
            };
            assert!(find_usage_error(error.as_ref()).is_none());
            assert_eq!(
                error.to_string(),
                format!(
                    "{option} can only be used in the top-level qpdf form, not with a subcommand"
                )
            );
        }
    }

    #[test]
    fn open_error_with_file_keeps_non_io_errors_outside_open_prefix() {
        let error = open_error_with_file(
            Path::new("bad.pdf"),
            flpdf::Error::parse(0, "malformed PDF").into(),
        );

        assert_eq!(
            error.to_string(),
            "bad.pdf: parse error at byte 0: malformed PDF"
        );
    }

    /// `ErrorKind` is coarser than `errno`: `EPERM` and `EACCES` both map to
    /// `PermissionDenied`, but `strerror` prints "Operation not permitted"
    /// for the first and "Permission denied" for the second, and qpdf prints
    /// whichever `strerror(errno)` returns
    /// (`QPDFSystemError::createWhat`, `QPDFSystemError.cc:13-29`). A real
    /// syscall failure carries the raw code, so it must not be flattened
    /// through the `ErrorKind` table.
    #[cfg(unix)]
    #[test]
    fn qpdf_open_io_error_keeps_errno_wording_error_kind_cannot_distinguish() {
        for (code, expected) in [(1, "Operation not permitted"), (13, "Permission denied")] {
            let error = std::io::Error::from_raw_os_error(code);
            assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
            assert_eq!(qpdf_open_io_error_message(&error), expected, "errno {code}");
        }
    }

    #[test]
    fn qpdf_open_io_error_uses_portable_permission_text() {
        let error = std::io::Error::from(std::io::ErrorKind::PermissionDenied);

        assert_eq!(qpdf_open_io_error_message(&error), "Permission denied");
        let error = std::io::Error::from(std::io::ErrorKind::AlreadyExists);
        assert_eq!(qpdf_open_io_error_message(&error), "File exists");
        let error = std::io::Error::other("native fallback");
        assert_eq!(qpdf_open_io_error_message(&error), "native fallback");
    }

    #[test]
    fn cli_command_builds_on_a_small_stack() {
        let command = std::thread::Builder::new()
            .name("small-stack-cli-command".to_owned())
            .stack_size(512 * 1024)
            .spawn(cli_command)
            .expect("small-stack thread should start")
            .join()
            .expect("Cli::command must not overflow a small stack");

        assert_eq!(command.get_name(), "flpdf");
    }

    #[test]
    fn cli_parse_from_builds_on_a_small_stack() {
        let args = std::thread::Builder::new()
            .name("small-stack-cli-parse".to_owned())
            .stack_size(512 * 1024)
            .spawn(|| cli_parse_from(vec![OsString::from("flpdf")]))
            .expect("small-stack thread should start")
            .join()
            .expect("Cli::parse_from must not overflow a small stack");

        assert!(args.command.is_none());
    }

    #[test]
    fn show_pages_writes_each_logical_line_incrementally() {
        let chunks = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let logger = Logger::create();
        let mut sink = ChunkRecordingSink {
            chunks: Arc::clone(&chunks),
        };
        assert_eq!(sink.identifier(), "chunk recording sink");
        sink.finish().unwrap();
        logger.set_info(Some(PipelineHandle::new(sink)));
        let mut pdf = Pdf::open_mem_owned(
            include_bytes!("../../../tests/fixtures/compat/one-page.pdf").to_vec(),
        )
        .unwrap();

        let mut job = Job::new();
        job.set_logger(logger);
        assert_eq!(job.show_pages(&mut pdf).unwrap(), JobExitCode::Success);

        let chunks = chunks.lock().unwrap();
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks.concat(), b"page 1: 3 0 R\n  content:\n    7 0 R\n");
    }

    // --- rewrite_qpdf_single_dash ---------------------------------------

    #[test]
    fn single_dash_long_with_equals_becomes_double_dash() {
        let out = rewrite_qpdf_single_dash(strs(&["flpdf", "-object-streams=generate"]));
        assert_eq!(out, strs(&["flpdf", "--object-streams=generate"]));
    }

    #[test]
    fn qpdf_bare_boolean_equals_values_are_discarded() {
        let out = normalize_qpdf_bare_equals(strs(&[
            "flpdf",
            "--check=ignored",
            "--qdf=ignored",
            "--static-id=ignored",
            "--verbose=ignored",
            "--preserve-unreferenced=ignored",
        ]));
        assert_eq!(
            out,
            strs(&[
                "flpdf",
                "--check",
                "--qdf",
                "--static-id",
                "--verbose",
                "--preserve-unreferenced",
            ])
        );
    }

    #[test]
    fn newline_before_endstream_discards_every_equals_value_spelling() {
        // `QPDFArgParser::addBare` leaves `choices` empty, and the dispatch
        // loop only rejects a supplied parameter when `choices` is non-empty
        // (`QPDFArgParser.cc:99-103,505-534`), so qpdf discards the suffix for
        // every spelling alike -- `never` included, which is why flpdf keeps
        // no `=never` value of its own.
        for value in ["y", "n", "never", "garbage", ""] {
            let args = strs(&["flpdf", &format!("--newline-before-endstream={value}")]);

            assert_eq!(
                normalize_qpdf_bare_equals(args),
                strs(&["flpdf", "--newline-before-endstream"]),
                "`=({value})` should normalize to the bare flag"
            );
        }
    }

    #[test]
    fn qpdf_bare_normalization_preserves_value_terminated_segments() {
        let args = strs(&[
            "flpdf",
            "--encrypt",
            "user",
            "owner",
            "256",
            "--qdf=an-encrypt-suboption-value",
            "--",
            "--check=after-segment",
        ]);
        assert_eq!(
            normalize_qpdf_bare_equals(args),
            strs(&[
                "flpdf",
                "--encrypt",
                "user",
                "owner",
                "256",
                "--qdf=an-encrypt-suboption-value",
                "--",
                "--check",
            ])
        );
    }

    #[test]
    fn double_dash_long_is_untouched() {
        let out = rewrite_qpdf_single_dash(strs(&["flpdf", "--qdf", "--static-id"]));
        assert_eq!(out, strs(&["flpdf", "--qdf", "--static-id"]));
    }

    #[test]
    fn known_short_flags_untouched() {
        // -o and -h are the only shorts flpdf declares; they must not be
        // rewritten to `--o`/`--h`.
        let out = rewrite_qpdf_single_dash(strs(&["flpdf", "-o", "path", "-h"]));
        assert_eq!(out, strs(&["flpdf", "-o", "path", "-h"]));
    }

    #[test]
    fn stdin_sentinel_survives_top_level_section_reset() {
        let out = rewrite_qpdf_single_dash(strs(&["flpdf", "-", "--"]));
        assert_eq!(out, strs(&["flpdf", "-"]));
    }

    #[test]
    fn attached_short_output_is_untouched() {
        let out = rewrite_qpdf_single_dash(strs(&["flpdf", "-o/tmp/out"]));
        assert_eq!(out, strs(&["flpdf", "-o/tmp/out"]));
    }

    #[test]
    fn each_segment_kind_recognizes_its_sub_options() {
        let parsed = arg_parser::ArgParser::from_command(cli_command())
            .parse(strs(&[
                "flpdf",
                "--encrypt",
                "-use-aes",
                "--",
                "--pages",
                "-range=1",
                "--",
                "--add-attachment",
                "-replace",
                "--",
                "--copy-attachments-from",
                "-prefix=copy-",
                "--",
            ]))
            .unwrap();

        assert_eq!(parsed.named_segments[0].tokens, ["--use-aes"]);
        assert_eq!(parsed.named_segments[1].tokens, ["--range=1"]);
        assert_eq!(parsed.named_segments[2].tokens, ["--replace"]);
        assert_eq!(parsed.named_segments[3].tokens, ["--prefix=copy-"]);
    }

    #[test]
    fn auxiliary_named_segment_classifier_covers_every_segment_kind() {
        let openers: &[&[u8]] = &[
            b"--encrypt",
            b"--pages",
            b"--add-attachment",
            b"--copy-attachments-from",
            b"--overlay",
            b"--underlay",
            b"--set-page-labels",
        ];
        for opener in openers {
            assert!(
                is_named_segment_option(opener),
                "every SegmentKind opener must be recognized by auxiliary scans"
            );
        }
        assert!(!is_named_segment_option(b"--ordinary-option"));
        assert!(!is_named_segment_option(b"--pages=value"));
    }

    #[test]
    fn collect_clap_long_options_includes_aliases() {
        let command = clap::Command::new("test")
            .arg(clap::Arg::new("mode").long("mode").alias("legacy-mode"));
        let parsed = arg_parser::ArgParser::from_command(command)
            .parse(strs(&["test", "-legacy-mode"]))
            .unwrap();

        assert_eq!(parsed.residual_args, os_strs(&["test", "--legacy-mode"]));
    }

    #[test]
    fn negative_number_positional_untouched() {
        // -1 / -0.5 are numeric positionals, never options.
        let out = rewrite_qpdf_single_dash(strs(&["flpdf", "-1", "-0.5"]));
        assert_eq!(out, strs(&["flpdf", "-1", "-0.5"]));
    }

    // --- extract_attachment_groups --------------------------------------

    #[test]
    fn extract_single_attachment_group_leaves_a_clap_dispatch_marker() {
        let argv = strs(&[
            "flpdf",
            "in.pdf",
            "--add-attachment",
            "one.txt",
            "--key=one",
            "--",
            "out.pdf",
        ]);
        let (residual, groups) = extract_attachment_groups(argv).unwrap();

        assert_eq!(
            residual,
            strs(&[
                "flpdf",
                "in.pdf",
                "--add-attachment",
                "one.txt",
                "--key=one",
                "--",
                "out.pdf",
            ])
        );
        assert_eq!(groups, vec![strs(&["one.txt", "--key=one"])]);
    }

    #[test]
    fn extract_repeated_attachment_groups_preserves_order_and_boundaries() {
        let argv = strs(&[
            "flpdf",
            "in.pdf",
            "--add-attachment",
            "one.txt",
            "--key=one",
            "--",
            "--add-attachment",
            "two.txt",
            "--key=two",
            "--",
            "out.pdf",
        ]);
        let (residual, groups) = extract_attachment_groups(argv).unwrap();

        // Every `--add-attachment` group is retained in `residual_args`, not
        // just the first: the `--job-json-file` route
        // (`preflight_qpdf_cli_events`) parses `raw_residual_args` through
        // the qpdf-compatible argv parser directly and needs every group,
        // matching `--copy-attachments-from`'s existing (never-truncated)
        // retention.
        assert_eq!(
            residual,
            strs(&[
                "flpdf",
                "in.pdf",
                "--add-attachment",
                "one.txt",
                "--key=one",
                "--",
                "--add-attachment",
                "two.txt",
                "--key=two",
                "--",
                "out.pdf",
            ])
        );
        assert_eq!(
            groups,
            vec![
                strs(&["one.txt", "--key=one"]),
                strs(&["two.txt", "--key=two"]),
            ]
        );
    }

    #[test]
    fn extract_attachment_groups_leaves_opaque_sibling_values_untouched() {
        let argv = strs(&[
            "flpdf",
            "--pages",
            "--add-attachment",
            "one.txt",
            "--",
            "out.pdf",
        ]);
        let (residual, groups) = extract_attachment_groups(argv.clone()).unwrap();

        assert_eq!(residual, argv);
        assert!(groups.is_empty());
    }

    #[test]
    fn extract_attachment_groups_rejects_an_unterminated_group() {
        let error = extract_attachment_groups(strs(&["flpdf", "--add-attachment", "one.txt"]))
            .expect_err("an attachment group must have a terminator");

        assert_eq!(error.to_string(), "missing -- at end of attachment options");
    }

    #[test]
    fn extract_attachment_groups_discards_the_equals_value_like_qpdfs_bare_option() {
        // qpdf's `--add-attachment` is a bare option (auto_job_init.hh:38's
        // addBare): `QPDFArgParser` silently discards any `=value` attached
        // to the flag itself, so a later plain positional token becomes the
        // file. Confirmed against /usr/bin/qpdf 11.9.0: `--add-attachment=
        // bogus.txt payload.txt --` embeds `payload.txt` and drops `bogus.txt`.
        let argv = strs(&[
            "flpdf",
            "in.pdf",
            "--add-attachment=bogus.txt",
            "payload.txt",
            "--",
            "out.pdf",
        ]);
        let (_, groups) = extract_attachment_groups(argv).unwrap();

        assert_eq!(groups, vec![strs(&["payload.txt"])]);
    }

    #[test]
    fn extract_attachment_groups_equals_form_with_no_positional_yields_an_empty_segment() {
        // Confirmed against /usr/bin/qpdf 11.9.0: `--add-attachment=x --`
        // errors "add attachment: no file specified" because nothing
        // follows the discarded `=value` to serve as the file.
        let argv = strs(&[
            "flpdf",
            "in.pdf",
            "--add-attachment=payload.txt",
            "--",
            "out.pdf",
        ]);
        let (_, groups) = extract_attachment_groups(argv).unwrap();

        assert_eq!(groups, vec![Vec::<String>::new()]);
    }

    #[test]
    fn extract_attachment_groups_normalizes_equals_form_sibling_segments() {
        for (equals_form, bare_form) in [
            ("--encrypt=discarded", "--encrypt"),
            ("--pages=discarded", "--pages"),
            (
                "--copy-attachments-from=discarded",
                "--copy-attachments-from",
            ),
        ] {
            let argv = strs(&[
                "flpdf",
                "in.pdf",
                equals_form,
                "source.pdf",
                "--",
                "out.pdf",
            ]);
            let (residual, groups) = extract_attachment_groups(argv).unwrap();
            assert!(
                groups.is_empty(),
                "sibling segment must not become attachment groups"
            );
            assert_eq!(
                residual,
                strs(&["flpdf", "in.pdf", bare_form, "source.pdf", "--", "out.pdf"]),
                "equals value must be discarded like qpdf for {equals_form}"
            );
        }
    }

    #[test]
    fn show_object_selector_integer_errors_match_qpdf() {
        let overflow = qpdf_selector_integer("9223372036854775808").expect_err("i64 overflow");
        assert_eq!(
            overflow.to_string(),
            "overflow/underflow converting 9223372036854775808 to 64-bit integer"
        );
        assert!(
            overflow.downcast_ref::<UsageError>().is_some(),
            "qpdf reports this as a QPDFUsage-class error (thrown from argv parsing, \
             before the input file is opened), so it must route through \
             flpdf-cli's usage_exit path rather than the generic error path"
        );

        // A digit run too long to even fit in the i128 staging type used to
        // detect i64 overflow (rather than merely exceeding i64's range).
        let huge = qpdf_selector_integer("99999999999999999999999999999999999999999999999999")
            .expect_err("digit run exceeding i128");
        assert_eq!(
            huge.to_string(),
            "overflow/underflow converting 99999999999999999999999999999999999999999999999999 to 64-bit integer"
        );
        assert!(huge.downcast_ref::<UsageError>().is_some());

        let narrowing = qpdf_selector_integer("2147483648").expect_err("i32 narrowing overflow");
        assert_eq!(
            narrowing.to_string(),
            "integer out of range converting 2147483648 from a 8-byte signed type to a 4-byte signed type"
        );
        assert!(narrowing.downcast_ref::<UsageError>().is_some());
    }
}
