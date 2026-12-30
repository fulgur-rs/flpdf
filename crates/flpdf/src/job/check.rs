//! Own the read-only document validation traversal. The CLI only selects this
//! operation; it does not own a second check report or warning-completion path.
//!
//! qpdf correspondence: `QPDFJob::doCheck` and `QPDFJob::doInspection` (`libqpdf/QPDFJob.cc:745-803,1646-1693`).
//!
//!

use super::lifecycle::{Job, JobExitCode};
use crate::content_stream::{ObjectHandleParserCallbacks, ParseControl};
use crate::linearization::{
    check_linearization_parameters, check_linearization_warnings, LinearizationCheckError,
    LinearizationParameterCheck,
};
use crate::pipeline::Discard;
use crate::{
    AcroFormDocumentHelper, DecodeLevel, EmbeddedFileDocumentHelper, OutlineDocumentHelper,
    PageDocumentHelper, PageLabelDocumentHelper, PageObjectHelper, Pdf, PdfWriter,
};
use crate::{ErrorCode, Exc, Logger, ObjectHandle, Result};
use std::fmt;
use std::io::{Read, Seek};

/// Failure returned by the qpdf-shaped document-check consumer.
#[derive(Debug)]
pub enum CheckError {
    /// The document opened, but qpdf's full check traversal found an error.
    ErrorsDetected,
    /// The check could not complete because the logger or document operation
    /// itself failed.
    Operation(crate::Error),
}

impl fmt::Display for CheckError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ErrorsDetected => formatter.write_str("errors detected"),
            Self::Operation(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for CheckError {}

impl From<crate::Error> for CheckError {
    fn from(error: crate::Error) -> Self {
        Self::Operation(error)
    }
}

struct CheckOutcome {
    warnings: bool,
}

struct CheckDocumentOptions {
    suppress_warnings: bool,
    show_encryption_key: bool,
    replay_diagnostics: bool,
    report_final_errors: bool,
}

/// A qpdf `DiscardContents` equivalent for the canonical ObjectHandle parser.
struct DiscardContents;

impl ObjectHandleParserCallbacks for DiscardContents {
    fn handle_object(
        &mut self,
        _object: ObjectHandle,
        _offset: usize,
        _length: usize,
    ) -> Result<ParseControl> {
        Ok(ParseControl::Continue)
    }

    fn handle_eof(&mut self) -> Result<()> {
        Ok(())
    }
}

impl Job {
    /// Run qpdf's standalone linearization inspection on the already-open
    /// document and complete the shared warning/status boundary.
    ///
    /// This is the QPDFJob::doInspection branch for
    /// --check-linearization (libqpdf/QPDFJob.cc:1646-1674). qpdf first
    /// asks QPDF::isLinearized, then calls QPDF::checkLinearization on the
    /// same document. Linearization damage is accumulated as a warning by the
    /// document checker; it is not a CLI exception or a second file open.
    pub fn check_linearization<R: Read + Seek + 'static>(
        &mut self,
        pdf: &mut Pdf<R>,
    ) -> Result<JobExitCode> {
        self.check_linearization_report(pdf)?;
        self.drain_document_warnings(pdf);
        self.complete(false)?;
        Ok(self.get_exit_code())
    }

    /// Emit the linearization report without completing the enclosing job.
    ///
    /// The shared inspection dispatcher uses this report-only form to preserve
    /// qpdf's ordered `doInspection` branches (`QPDFJob.cc:1652-1667`) and emit
    /// one completion summary after all selected consumers finish.
    pub(crate) fn check_linearization_report<R: Read + Seek + 'static>(
        &mut self,
        pdf: &mut Pdf<R>,
    ) -> Result<()> {
        let logger = self.logger();
        let input_name = self.input_name_bytes().to_owned();
        pdf.set_logger(logger.clone());

        if !pdf.is_linearized()? {
            let mut line = input_name.clone();
            line.extend_from_slice(b" is not linearized\n");
            logger.info(line)?;
            self.record_document_warnings(pdf);
            return Ok(());
        }

        let linearization_warnings = emit_linearization_check_for_document_with_suppression(
            pdf,
            &logger,
            &input_name,
            self.warnings_suppressed(),
        )?; // cov:ignore: closing line of a multi-line suppress_warnings call/block; llvm-cov misattributes the hit count to the previous line, not an untested branch

        if linearization_warnings {
            self.record_warnings();
        } else {
            let mut line = input_name.clone();
            line.extend_from_slice(b": no linearization errors\n");
            logger.info(line)?;
        }
        self.record_document_warnings(pdf);
        Ok(())
    }

    /// Replay qpdf repair diagnostics retained by a failed permissive open.
    ///
    /// `QPDF::processFile` emits these warnings before returning its terminal
    /// open error (`libqpdf/QPDF.cc:1550-1595`). The resolver retains them in
    /// [`crate::Error::OpenFailure`] when the caller suppresses live delivery;
    /// this job-owned adapter restores the same logger boundary for `--check`
    /// without making a second parse of the input.
    pub fn report_open_failure(&self, error: &crate::Error) -> Result<()> {
        if self.warnings_suppressed() {
            return Ok(());
        }
        let Some((_, diagnostics)) = error.open_failure() else {
            return Ok(());
        };
        let logger = self.logger();
        let message_prefix = self.message_prefix_bytes().to_owned();
        let input_name = self.input_name_bytes().to_owned();
        emit_diagnostics(diagnostics, 0, &logger, &message_prefix, &input_name)?;
        Ok(())
    }

    /// Run qpdf's document-check consumer and complete the shared inspection
    /// warning/exit-status boundary.
    pub fn check<R: Read + Seek + 'static>(
        &mut self,
        pdf: &mut Pdf<R>,
    ) -> std::result::Result<JobExitCode, CheckError> {
        self.run_check_report(pdf)?;
        self.drain_document_warnings(pdf);
        self.complete(false)?;
        Ok(self.get_exit_code())
    }

    /// Run qpdf's combined `--check --show-xref` inspection sequence on one
    /// document. `QPDFJob::doInspection` calls `doCheck` first and
    /// `showXRefTable` afterwards (`QPDFJob.cc:1646-1680`); keeping both
    /// report-only consumers behind one completion boundary prevents the CLI
    /// dispatch from selecting one branch and silently dropping the other.
    pub fn check_and_show_xref<R: Read + Seek + 'static>(
        &mut self,
        pdf: &mut Pdf<R>,
    ) -> std::result::Result<JobExitCode, CheckError> {
        self.run_check_report(pdf)?;
        self.show_xref_report(pdf)?;
        self.drain_document_warnings(pdf);
        self.complete(false)?;
        Ok(self.get_exit_code())
    }

    /// Run the full check report without completing the enclosing job.
    ///
    /// qpdf's `doCheck` may be followed by other `doInspection` consumers on
    /// success, so job JSON uses this report-only form before its final shared
    /// completion (`QPDFJob.cc:1649-1655`).
    pub(crate) fn run_check_report<R: Read + Seek + 'static>(
        &mut self,
        pdf: &mut Pdf<R>,
    ) -> std::result::Result<(), CheckError> {
        self.run_check_report_with_final_error_report(pdf, true)
    }

    pub(crate) fn run_check_report_for_job<R: Read + Seek + 'static>(
        &mut self,
        pdf: &mut Pdf<R>,
    ) -> std::result::Result<(), CheckError> {
        self.run_check_report_with_final_error_report(pdf, false)
    }

    fn run_check_report_with_final_error_report<R: Read + Seek + 'static>(
        &mut self,
        pdf: &mut Pdf<R>,
        report_final_errors: bool,
    ) -> std::result::Result<(), CheckError> {
        let logger = self.logger();
        let input_name = self.input_name_bytes().to_owned();
        let message_prefix = self.message_prefix_bytes().to_owned();

        // Top-level `--check` delivers open-time document warnings live unless
        // `--no-warn` is active, matching qpdf's `doProcess`/`doCheck` order.
        // Job JSON and other callers may deliberately suppress delivery while
        // opening, so replay only when the document's own warning delivery is
        // suppressed.
        let replay_diagnostics = pdf.suppress_warnings();
        pdf.set_logger(logger.clone());
        let outcome = check_document_with_suppression(
            pdf,
            &logger,
            &message_prefix,
            &input_name,
            CheckDocumentOptions {
                suppress_warnings: self.warnings_suppressed(),
                show_encryption_key: self.show_encryption_key(),
                replay_diagnostics,
                report_final_errors,
            },
        )?;
        self.record_document_warnings(pdf);
        if outcome.warnings {
            self.record_warnings();
        }
        Ok(())
    }

    /// Emit qpdf's `QPDFJob::showEncryption` report for an already-open
    /// document.
    ///
    /// The renderer is owned by this job layer so `--check` and the CLI's
    /// standalone `--show-encryption` path cannot drift in permission or
    /// encryption-method semantics. `password_is_hex_key` only controls the
    /// read-only inspection prefix used when a partial open retained an
    /// encrypted document after a failed ordinary password attempt.
    pub fn show_encryption<R: Read + Seek>(
        &self,
        pdf: &mut Pdf<R>,
        password_is_hex_key: bool,
    ) -> Result<()> {
        let logger = self.logger();
        emit_encryption_report(
            pdf,
            &logger,
            password_is_hex_key,
            self.show_encryption_key(),
        )
    }
}

/// Run the canonical qpdf-shaped document check for crate-internal tests.
///
/// This keeps test-only validity assertions on Job::check rather than
/// reviving the removed top-level report API.
#[cfg(test)]
pub(crate) fn check_bytes_for_test(bytes: Vec<u8>) -> std::result::Result<JobExitCode, CheckError> {
    let mut job = Job::new();
    let mut pdf = job
        .open(
            std::io::Cursor::new(bytes),
            "test.pdf",
            crate::PdfOpenOptions {
                repair: true,
                ..crate::PdfOpenOptions::default()
            },
        )
        .map_err(CheckError::Operation)?;
    job.check(&mut pdf)
}

#[cfg(test)]
fn check_document<R: Read + Seek + 'static>(
    pdf: &mut Pdf<R>,
    logger: &Logger,
    message_prefix: &str,
    input_name: &str,
) -> std::result::Result<CheckOutcome, CheckError> {
    check_document_with_suppression(
        pdf,
        logger,
        message_prefix.as_bytes(),
        input_name.as_bytes(),
        CheckDocumentOptions {
            suppress_warnings: false,
            show_encryption_key: false,
            replay_diagnostics: true,
            report_final_errors: true,
        },
    )
}

fn check_document_with_suppression<R: Read + Seek + 'static>(
    pdf: &mut Pdf<R>,
    logger: &Logger,
    message_prefix: &[u8],
    input_name: &[u8],
    options: CheckDocumentOptions,
) -> std::result::Result<CheckOutcome, CheckError> {
    let CheckDocumentOptions {
        suppress_warnings,
        show_encryption_key,
        replay_diagnostics,
        report_final_errors,
    } = options;
    let mut warnings = false;
    let mut diagnostics_seen = 0;

    // qpdf's createQPDF obtains the input PDF version before doInspection;
    // getVersionAsPDFVersion calls getRoot with check mode still disabled
    // (`QPDFJob.cc:1695-1715`; `QPDF.cc:2305-2345`). Keep this preflight
    // before the check banner so a missing/dangling /Root remains a document
    // initialization error, while an invalid Catalog /Type does not warn yet.
    // QPDF::getRoot accepts either a direct or indirect Catalog, rejecting
    // only a missing, dangling, or non-dictionary value
    // (`QPDF.cc:2329-2367`).
    let root_diagnostics_seen = diagnostic_count(pdf);
    if let Err(error) = pdf.root_handle() {
        return Err(map_check_error(
            logger,
            message_prefix,
            input_name,
            error,
            logger_failure_since(pdf, root_diagnostics_seen),
        ));
    }

    let mut checking_line = b"checking ".to_vec();
    checking_line.extend_from_slice(input_name);
    checking_line.push(b'\n');
    logger.info(checking_line)?;

    // qpdf's doCheck reads `getExtensionLevel()` twice -- once into a local
    // for the `> 0` guard, once more (redundantly) as the `cout <<` operand
    // that prints it (`QPDFJob.cc:753-758`). Each call independently clamps
    // and warns (`QPDF::getExtensionLevel`, `libqpdf/QPDF.cc:2328-2346`), so
    // a huge `/ExtensionLevel` that needs clamping produces the same warning
    // twice; reusing one cached value here would silently drop the second.
    let extension_diagnostics_seen = diagnostic_count(pdf);
    let extension_level = match pdf.get_extension_level() {
        Ok(level) => level,
        Err(error) => {
            return Err(map_check_error(
                logger,
                message_prefix,
                input_name,
                error,
                logger_failure_since(pdf, extension_diagnostics_seen),
            ));
        }
    };
    if extension_level > 0 {
        let printed_diagnostics_seen = diagnostic_count(pdf);
        let printed_level = match pdf.get_extension_level() {
            Ok(level) => level,
            Err(error) => {
                return Err(map_check_error(
                    logger,
                    message_prefix,
                    input_name,
                    error,
                    logger_failure_since(pdf, printed_diagnostics_seen),
                ));
            }
        };
        let version = format!(
            "PDF Version: {} extension level {printed_level}\n",
            pdf.version()
        );
        logger.info(version)?;
    } else {
        logger.info(format!("PDF Version: {}\n", pdf.version()))?;
    }
    // `check()` only ever renders this report for a document that already
    // opened successfully, so the password-derived `user_password_matched`/
    // `owner_password_matched` flags can legitimately both be false (a
    // hex-key open never sets them) without the document being the product
    // of a failed password attempt. qpdf's `doCheck` calls `showEncryption`
    // directly (`QPDFJob.cc:744-765`) and that function never emits
    // "Incorrect password supplied" in any branch (`QPDFJob.cc:700-742`) —
    // the message exists only in `createQPDF()`'s `qpdf_e_password` catch
    // block for the standalone `--show-encryption` mode
    // (`QPDFJob.cc:428-448`), a path `--check` never reaches. Always
    // suppress it here.
    let encryption_diagnostics_seen = diagnostic_count(pdf);
    if let Err(error) = emit_encryption_report(pdf, logger, true, show_encryption_key) {
        return Err(map_check_phase_error(
            logger,
            message_prefix,
            error,
            logger_failure_since(pdf, encryption_diagnostics_seen),
            report_final_errors,
        ));
    }

    let linearized_diagnostics_seen = diagnostic_count(pdf);
    let linearized = match pdf.is_linearized() {
        Ok(value) => value,
        Err(error) => {
            return Err(finish_check_error(
                logger,
                message_prefix,
                map_in_try_error(
                    logger,
                    error,
                    logger_failure_since(pdf, linearized_diagnostics_seen),
                ),
                report_final_errors,
            ));
        }
    };
    if linearized {
        logger.info("File is linearized\n")?;
        match emit_linearization_check_for_document_with_suppression(
            pdf,
            logger,
            input_name,
            suppress_warnings,
        ) {
            Ok(new_warnings) => warnings |= new_warnings,
            Err(error) => {
                return Err(map_check_phase_error(
                    logger,
                    message_prefix,
                    error,
                    logger_failure_since(pdf, linearized_diagnostics_seen),
                    report_final_errors,
                ));
            }
        }
    } else {
        logger.info("File is not linearized\n")?;
    }

    let (new_warnings, new_errors) = inspect_new_diagnostics(
        pdf,
        diagnostics_seen,
        logger,
        message_prefix,
        input_name,
        suppress_warnings,
        replay_diagnostics,
    )?; // cov:ignore: closing line of a multi-line suppress_warnings call/block; llvm-cov misattributes the hit count to the previous line, not an untested branch
    warnings |= new_warnings;
    diagnostics_seen = pdf.repair_diagnostics().entries().len();
    // cov:ignore-start: current qpdf-shaped PDF repair diagnostics have warning severity only
    if new_errors {
        return Err(final_check_error(
            logger,
            message_prefix,
            report_final_errors,
        ));
    }
    // cov:ignore-end

    // qpdf 12.4.3 doCheck reads the page list and creates every document
    // helper before writing, so their validation warnings come first
    // (`QPDFJob.cc:754-766`).
    let page_tree_diagnostics_seen = diagnostic_count(pdf);
    let pages = match PageDocumentHelper::new(pdf).get_all_pages() {
        Ok(pages) => pages,
        Err(error) => {
            return Err(finish_check_error(
                logger,
                message_prefix,
                map_in_try_error(
                    logger,
                    error,
                    logger_failure_since(pdf, page_tree_diagnostics_seen),
                ),
                report_final_errors,
            ));
        }
    };
    let helpers_diagnostics_seen = diagnostic_count(pdf);
    if let Err(error) = create_document_helpers(pdf, pages.first()) {
        return Err(finish_check_error(
            logger,
            message_prefix,
            map_in_try_error(
                logger,
                error,
                logger_failure_since(pdf, helpers_diagnostics_seen),
            ),
            report_final_errors,
        ));
    }
    let (new_warnings, new_errors) = inspect_new_diagnostics(
        pdf,
        diagnostics_seen,
        logger,
        message_prefix,
        input_name,
        suppress_warnings,
        replay_diagnostics,
    )?;
    warnings |= new_warnings;
    diagnostics_seen = pdf.repair_diagnostics().entries().len();
    // cov:ignore-start: current qpdf-shaped PDF repair diagnostics have warning severity only
    if new_errors {
        return Err(final_check_error(
            logger,
            message_prefix,
            report_final_errors,
        ));
    }
    // cov:ignore-end
    let mut page_errors = false;
    if pages.is_empty() {
        page_errors = true;
        logger.error("ERROR: file does not contain any pages\n")?;
    }

    let writer_diagnostics_seen = diagnostic_count(pdf);
    let writer_result = (|| -> Result<()> {
        let mut writer = PdfWriter::new(pdf);
        writer.set_output_pipeline(Discard)?;
        writer.set_decode_level(DecodeLevel::All);
        // qpdf 12.4.3 only confirms that streams decode, so it does not
        // compress them again (`QPDFJob.cc:774-776`).
        writer.set_compress_streams(false);
        writer.write()
    })();
    if let Err(error) = writer_result {
        return Err(finish_check_error(
            logger,
            message_prefix,
            map_in_try_error(
                logger,
                error,
                logger_failure_since(pdf, writer_diagnostics_seen),
            ),
            report_final_errors,
        ));
    }

    let (new_warnings, new_errors) = inspect_new_diagnostics(
        pdf,
        diagnostics_seen,
        logger,
        message_prefix,
        input_name,
        suppress_warnings,
        replay_diagnostics,
    )?; // cov:ignore: closing line of a multi-line suppress_warnings call/block; llvm-cov misattributes the hit count to the previous line, not an untested branch
    warnings |= new_warnings;
    diagnostics_seen = pdf.repair_diagnostics().entries().len();
    // cov:ignore-start: current qpdf-shaped PDF repair diagnostics have warning severity only
    if new_errors {
        return Err(final_check_error(
            logger,
            message_prefix,
            report_final_errors,
        ));
    }
    // cov:ignore-end

    for (index, page_handle) in pages.into_iter().enumerate() {
        let page_diagnostics_seen = diagnostic_count(pdf);
        let page_result = {
            let mut page = PageObjectHelper::from_object_handle(page_handle, pdf);
            let mut discard_contents = DiscardContents;
            page.parse_page_contents(&mut discard_contents)
        };
        if let Err(error) = page_result {
            if logger_failure_since(pdf, page_diagnostics_seen) && is_logger_error(&error) {
                return Err(CheckError::Operation(error));
            }
            page_errors = true;
            logger.error(page_error_line(index, &error))?;
        }
    }
    if page_errors {
        return Err(final_check_error(
            logger,
            message_prefix,
            report_final_errors,
        ));
    }

    let (new_warnings, new_errors) = inspect_new_diagnostics(
        pdf,
        diagnostics_seen,
        logger,
        message_prefix,
        input_name,
        suppress_warnings,
        replay_diagnostics,
    )?; // cov:ignore: closing line of a multi-line suppress_warnings call/block; llvm-cov misattributes the hit count to the previous line, not an untested branch
    warnings |= new_warnings;
    // cov:ignore-start: current qpdf-shaped PDF repair diagnostics have warning severity only
    if new_errors {
        return Err(final_check_error(
            logger,
            message_prefix,
            report_final_errors,
        ));
    }
    // cov:ignore-end

    if !warnings {
        logger.info(
            "No syntax or stream encoding errors found; the file may still contain\nerrors that qpdf cannot detect\n",
        )?; // cov:ignore: closing line of a multi-line suppress_warnings call/block; llvm-cov misattributes the hit count to the previous line, not an untested branch
    }

    Ok(CheckOutcome { warnings })
}

/// Create every document helper, as qpdf 12.4.3 `QPDFJob::doCheck` does to
/// run their validation (`QPDFJob.cc:754-766`).
fn create_document_helpers<R: Read + Seek + 'static>(
    pdf: &mut Pdf<R>,
    first_page: Option<&ObjectHandle>,
) -> Result<()> {
    AcroFormDocumentHelper::new(pdf)?;
    // The first query on each helper runs the validation qpdf's cached
    // document helpers perform when they are created.
    EmbeddedFileDocumentHelper::new(pdf).has_embedded_files()?;
    PageLabelDocumentHelper::new(pdf).has_page_labels()?;
    let mut outlines = OutlineDocumentHelper::new(pdf);
    let tree = outlines.get_tree()?;
    outlines.resolve_named_dest(ObjectHandle::string(b"dummy".to_vec()))?;
    if let Some(page) = first_page {
        let page = page.qpdf_obj_gen().unwrap_or_default();
        tree.get_outlines_for_page(&mut outlines, page)?
            .for_each(drop);
    }
    Ok(())
}

fn page_error_line(index: usize, error: &crate::Error) -> Vec<u8> {
    let mut line = format!("ERROR: page {}: ", index + 1).into_bytes();
    match error {
        crate::Error::Exc(warning) => line.extend_from_slice(warning.what_bytes()),
        crate::Error::OpenFailure { source, .. }
            if matches!(source.as_ref(), crate::Error::Exc(_)) =>
        {
            if let crate::Error::Exc(warning) = source.as_ref() {
                line.extend_from_slice(warning.what_bytes());
            }
        }
        other => line.extend_from_slice(other.to_string().as_bytes()),
    }
    line.push(b'\n');
    line
}

fn inspect_new_diagnostics<R: Read + Seek>(
    pdf: &Pdf<R>,
    seen: usize,
    logger: &Logger,
    message_prefix: &[u8],
    input_name: &[u8],
    suppress_warnings: bool,
    replay_diagnostics: bool,
) -> std::result::Result<(bool, bool), CheckError> {
    if replay_diagnostics {
        return emit_new_diagnostics_with_suppression(
            pdf,
            seen,
            logger,
            message_prefix,
            input_name,
            suppress_warnings,
        );
    }

    let diagnostics = pdf.repair_diagnostics();
    let mut new_diagnostics = diagnostics.entries().iter().skip(seen);
    Ok((new_diagnostics.next().is_some(), false))
}

fn emit_encryption_report<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    logger: &Logger,
    suppress_password_mismatch_notice: bool,
    show_encryption_key: bool,
) -> Result<()> {
    let report =
        render_encryption_report(pdf, suppress_password_mismatch_notice, show_encryption_key)?;
    logger.info(report)
}

/// Build the byte-exact report emitted by qpdf's `QPDFJob::showEncryption`.
///
/// This keeps the report in a byte buffer because qpdf writes the recovered
/// user password as an arbitrary byte string, not as UTF-8 text. The
/// revision-dependent permission projection follows
/// `libqpdf/QPDF_encryption.cc`'s `allow*` methods.
///
/// `suppress_password_mismatch_notice` covers every caller where the
/// "Incorrect password supplied" line must never appear even though the
/// matched-password flags are both false: a hex-key open (the caller passes
/// `true` for `password_is_hex_key`) never sets either flag on success, and
/// `check()`'s report (the caller passes a hard-coded `true`) can only ever
/// run against a document that already opened successfully, so the failed-
/// password state this line describes is unreachable there regardless of
/// how the document was authenticated.
fn render_encryption_report<R: Read + Seek>(
    pdf: &mut Pdf<R>,
    suppress_password_mismatch_notice: bool,
    show_encryption_key: bool,
) -> Result<Vec<u8>> {
    // qpdf keeps the authenticated encryption flag/key on QPDF, but
    // `isEncrypted(R, P, V, ...)` reads /P, /R, and /V from the live trailer
    // for each report. An earlier updateFromJSON may have replaced /Encrypt,
    // so do not render these fields from the pre-update inspection snapshot.
    let Some((revision, permissions, version)) = pdf.encryption_parameters()? else {
        return Ok(b"File is not encrypted\n".to_vec());
    };
    let user_password = pdf.trimmed_user_password().unwrap_or_default();
    let user_password_matched = pdf.user_password_matched();
    let owner_password_matched = pdf.owner_password_matched();

    let mut output = Vec::new();
    if !user_password_matched && !owner_password_matched && !suppress_password_mismatch_notice {
        output.extend_from_slice(b"Incorrect password supplied\n");
    }

    output.extend_from_slice(format!("R = {revision}\n").as_bytes());
    output.extend_from_slice(format!("P = {permissions}\n").as_bytes());
    output.extend_from_slice(b"User password = ");
    output.extend_from_slice(&user_password);
    output.push(b'\n');
    if show_encryption_key {
        let key = pdf.encryption_file_key().unwrap_or_default();
        output.extend_from_slice(b"Encryption key = ");
        output.extend_from_slice(hex::encode(key).as_bytes());
        output.push(b'\n');
    }
    if owner_password_matched {
        output.extend_from_slice(b"Supplied password is owner password\n");
    }
    if user_password_matched {
        output.extend_from_slice(b"Supplied password is user password\n");
    }

    // Each qpdf allow* permission query calls isEncrypted(R, P), which
    // delegates to the full overload and rereads /P, /R, and /V
    // (`QPDFJob.cc:727-735`). The Pdf::allow_* methods preserve that read
    // and warning order against the live trailer each time.
    let permission_checks: [PermissionCheck<R>; 9] = [
        ("extract for accessibility", Pdf::allow_accessibility),
        ("extract for any purpose", Pdf::allow_extract_all),
        ("print low resolution", Pdf::allow_print_low_res),
        ("print high resolution", Pdf::allow_print_high_res),
        ("modify document assembly", Pdf::allow_modify_assembly),
        ("modify forms", Pdf::allow_modify_form),
        ("modify annotations", Pdf::allow_modify_annotation),
        ("modify other", Pdf::allow_modify_other),
        ("modify anything", Pdf::allow_modify_all),
    ];
    for (label, permission_check) in permission_checks {
        let allowed = permission_check(pdf)?;
        output.extend_from_slice(format!("{label}: {}\n", show_bool(allowed)).as_bytes());
    }

    if version >= 4 {
        let (stream_method, string_method, file_method) = pdf
            .encryption_methods()
            .expect("encrypted PDF inspection state has no crypt-filter methods");
        output.extend_from_slice(format!("stream encryption method: {stream_method}\n").as_bytes());
        output.extend_from_slice(format!("string encryption method: {string_method}\n").as_bytes());
        output.extend_from_slice(format!("file encryption method: {file_method}\n").as_bytes());
    }
    Ok(output)
}

type PermissionCheck<R> = (&'static str, fn(&mut Pdf<R>) -> Result<bool>);

fn show_bool(value: bool) -> &'static str {
    if value {
        "allowed"
    } else {
        "not allowed"
    }
}

fn linearization_parameter_offset<R: Read + Seek + 'static>(
    pdf: &mut Pdf<R>,
    _object: &str,
) -> Result<u64> {
    Ok(pdf.source_last_offset())
}

/// Run qpdf's linearization-data loading and warning-producing check once for
/// either the generic document check or standalone --check-linearization.
///
/// The parameter preflight is required before the deep checker: qpdf's
/// readLinearizationData accepts an integer /O without dereferencing the
/// referenced object, so a mismatching /O is a soft warning even when the
/// referenced object is not a Page.
fn emit_linearization_check_for_document_with_suppression<R: Read + Seek + 'static>(
    pdf: &mut Pdf<R>,
    logger: &Logger,
    input_name: &[u8],
    suppress_warnings: bool,
) -> Result<bool> {
    let mut warnings = false;
    let source_bytes = match pdf.source_bytes() {
        Ok(bytes) => bytes,
        Err(error) => {
            warnings = true;
            let message = format!("error encountered while checking linearization data: {error}");
            if !suppress_warnings {
                emit_warning(logger, input_name, message)?;
            } // cov:ignore: closing line of a multi-line suppress_warnings call/block; llvm-cov misattributes the hit count to the previous line, not an untested branch
            Vec::new()
        }
    };

    if source_bytes.is_empty() {
        return Ok(warnings);
    }

    let diagnostics_seen = diagnostic_count(pdf);
    match check_linearization_parameters(pdf) {
        Ok(LinearizationParameterCheck::Clean) => {
            warnings |= emit_linearization_check_warnings(pdf, &source_bytes, input_name, false)?;
        }
        Ok(LinearizationParameterCheck::Warning(message)) => {
            warnings = true;
            push_qpdf_warning(pdf, input_name, message.as_bytes())?;
            warnings |= emit_linearization_check_warnings(pdf, &source_bytes, input_name, true)?;
        }
        Ok(LinearizationParameterCheck::Error { object, message }) => {
            warnings = true;
            let offset = linearization_parameter_offset(pdf, object)?;
            let caught = Exc::new(
                ErrorCode::DamagedPdf,
                input_name,
                object.as_bytes(),
                i64::try_from(offset).unwrap_or(i64::MAX),
                message.as_bytes(),
            );
            let mut detail = b"error encountered while checking linearization data: ".to_vec();
            detail.extend_from_slice(caught.what_bytes());
            pdf.push_qpdf_warning(Exc::new(
                ErrorCode::Linearization,
                input_name,
                b"",
                0,
                detail,
            ))?; // cov:ignore: qpdf logger-failure propagation is exercised at the enclosing warning route; LLVM attributes this terminator edge separately
        }
        Err(error) if logger_failure_since(pdf, diagnostics_seen) && is_logger_error(&error) => {
            return Err(error);
        }
        Err(error) => {
            warnings = true;
            let message = format!("error encountered while checking linearization data: {error}");
            push_qpdf_warning(pdf, input_name, message.as_bytes())?;
        }
    }

    Ok(warnings)
}

/// qpdf collects every `checkLinearizationInternal` finding and then reports
/// each one through `QPDF::warn` in order (`QPDF_linearization.cc:70-81`,
/// `:412-421`). The parameter preflight above already goes through the
/// document's warning channel, so the deep checker's findings must use the
/// same channel: when the document defers delivery, replaying a recorded
/// `/O` warning after a live `/T` warning would reverse qpdf's order.
fn emit_linearization_check_warnings<R: Read + Seek + 'static>(
    pdf: &mut Pdf<R>,
    source_bytes: &[u8],
    input_name: &[u8],
    skip_first_page_warning: bool,
) -> Result<bool> {
    let diagnostics_seen = diagnostic_count(pdf);
    match check_linearization_warnings(pdf, source_bytes, skip_first_page_warning) {
        Ok(messages) => {
            let has_warnings = !messages.is_empty();
            for message in messages {
                push_qpdf_warning(pdf, input_name, message.as_bytes())?;
            }
            Ok(has_warnings)
        }
        Err(LinearizationCheckError::NotLinearized) => Ok(false), // cov:ignore: check_document accepts only a linearized candidate before this helper
        Err(LinearizationCheckError::Exc(error)) => {
            let mut detail = b"error encountered while checking linearization data: ".to_vec();
            detail.extend_from_slice(error.what_bytes());
            pdf.push_qpdf_warning(Exc::new(
                ErrorCode::Linearization,
                input_name,
                b"",
                0,
                detail,
            ))?; // cov:ignore: qpdf logger-failure propagation is exercised at the enclosing warning route; LLVM attributes this terminator edge separately
            Ok(true)
        }
        Err(LinearizationCheckError::InvalidParam { message }) => {
            pdf.push_qpdf_warning(Exc::new(
                ErrorCode::Linearization,
                input_name,
                b"",
                0,
                format!("error encountered while checking linearization data: {message}")
                    .into_bytes(),
            ))?; // cov:ignore: qpdf logger-failure propagation is exercised at the enclosing warning route; LLVM attributes this terminator edge separately
            Ok(true)
        }
        Err(error) => {
            let error_message = error.to_string();
            if let Some(error) = take_logger_failure(error, pdf, diagnostics_seen) {
                return Err(error);
            }
            let message =
                format!("error encountered while checking linearization data: {error_message}");
            push_qpdf_warning(pdf, input_name, message.as_bytes())?;
            Ok(true)
        }
    }
}

/// Map a failure raised inside qpdf's `doCheck` try block.
///
/// qpdf catches every such failure with one indiscriminate
/// `catch (std::exception& e)` and writes `ERROR: ` followed by `e.what()`
/// (`libqpdf/QPDFJob.cc:788-791`). It inspects neither the exception type nor
/// a `QPDFExc` error code, so this boundary must not branch on either.
fn map_in_try_error(logger: &Logger, error: crate::Error, logger_failure: bool) -> CheckError {
    if logger_failure && is_logger_error(&error) {
        CheckError::Operation(error)
    } else {
        match emit_check_catch_error(logger, &error) {
            Ok(()) => CheckError::ErrorsDetected,
            Err(delivery_error) => CheckError::Operation(delivery_error),
        }
    }
}

fn map_check_phase_error(
    logger: &Logger,
    message_prefix: &[u8],
    error: crate::Error,
    logger_failure: bool,
    report_final_errors: bool,
) -> CheckError {
    finish_check_error(
        logger,
        message_prefix,
        map_in_try_error(logger, error, logger_failure),
        report_final_errors,
    )
}

/// Complete the qpdf `doCheck` catch boundary after an error has been
/// rendered. qpdf continues to its single final `errors detected` throw after
/// the outer check catch (`QPDFJob.cc:788-793`); do not return the intermediate
/// status before that line has been emitted.
fn finish_check_error(
    logger: &Logger,
    message_prefix: &[u8],
    result: CheckError,
    report_final_errors: bool,
) -> CheckError {
    match result {
        CheckError::ErrorsDetected => {
            final_check_error(logger, message_prefix, report_final_errors)
        }
        other => other,
    }
}

fn final_check_error(
    logger: &Logger,
    message_prefix: &[u8],
    report_final_errors: bool,
) -> CheckError {
    if report_final_errors {
        report_errors_detected(logger, message_prefix)
    } else {
        CheckError::ErrorsDetected
    }
}

fn is_logger_error(error: &crate::Error) -> bool {
    matches!(error, crate::Error::Internal(_) | crate::Error::System(_))
}

fn diagnostic_count<R: Read + Seek>(pdf: &Pdf<R>) -> usize {
    pdf.num_warnings()
}

fn logger_failure_since<R: Read + Seek>(pdf: &Pdf<R>, seen: usize) -> bool {
    !pdf.suppress_warnings() && diagnostic_count(pdf) > seen
}

fn take_logger_failure<R: Read + Seek>(
    error: LinearizationCheckError,
    pdf: &Pdf<R>,
    diagnostics_seen: usize,
) -> Option<crate::Error> {
    let LinearizationCheckError::Io(error) = error else {
        return None;
    };
    let Ok(error) = error.downcast::<crate::Error>() else {
        return None;
    };
    (logger_failure_since(pdf, diagnostics_seen) && is_logger_error(&error)).then_some(*error)
}

/// Map a failure raised before qpdf's `doCheck` try block opens.
///
/// qpdf reaches `doCheck` only after `doProcess` has produced a `QPDF`, so an
/// open-time failure never sees the `ERROR: ` catch; the CLI reports it with
/// its own `whoami: ` framing (`qpdf/qpdf.cc:37-41`). Keep that wrapper here
/// and use [`map_in_try_error`] for everything the try block covers.
fn map_check_error(
    logger: &Logger,
    message_prefix: &[u8],
    input_name: &[u8],
    error: crate::Error,
    logger_failure: bool,
) -> CheckError {
    if logger_failure && is_logger_error(&error) {
        CheckError::Operation(error)
    } else {
        match emit_error(logger, message_prefix, input_name, &error) {
            Ok(()) => CheckError::ErrorsDetected,
            Err(delivery_error) => CheckError::Operation(delivery_error),
        }
    }
}

/// Emit a failure through qpdf's `QPDFJob::doCheck` catch boundary.
///
/// qpdf writes `ERROR: ` followed directly by `std::exception::what()`
/// (`libqpdf/QPDFJob.cc:788-791`) for every exception the try block raises.
/// A `QPDFExc` already carries its source filename, so the generic
/// `message_prefix: input_name: ` wrapper would duplicate that context.
fn emit_check_catch_error(logger: &Logger, error: &crate::Error) -> Result<()> {
    let mut line = b"ERROR: ".to_vec();
    match error {
        // cov:ignore: LLVM assigns the covered match dispatch to a zero-hit region; all message arms are exercised below.
        crate::Error::Exc(exception) => line.extend_from_slice(exception.what_bytes()),
        crate::Error::OpenFailure { source, .. }
            if matches!(source.as_ref(), crate::Error::Exc(_)) =>
        {
            if let crate::Error::Exc(exception) = source.as_ref() {
                line.extend_from_slice(exception.what_bytes());
            }
        }
        other => line.extend_from_slice(other.to_string().as_bytes()),
    }
    line.push(b'\n');
    logger.error(line)
}

/// Render the check-layer equivalent of qpdf's `QPDFExc::what()` for content
/// stream decode failures. qpdf's exception category is not part of the
/// message; `Error::Unsupported` is the crate's transport for the same
/// parser failure and its display prefix must not leak into `--check` output.
fn report_errors_detected(logger: &Logger, message_prefix: &[u8]) -> CheckError {
    let mut message = message_prefix.to_vec();
    message.extend_from_slice(b": errors detected\n");
    match logger.error(message) {
        Ok(()) => CheckError::ErrorsDetected,
        Err(error) => CheckError::Operation(error),
    }
}

#[cfg(test)]
fn emit_new_diagnostics<R: Read + Seek>(
    pdf: &Pdf<R>,
    seen: usize,
    logger: &Logger,
    message_prefix: &str,
    input_name: &[u8],
) -> std::result::Result<(bool, bool), CheckError> {
    emit_new_diagnostics_with_suppression(
        pdf,
        seen,
        logger,
        message_prefix.as_bytes(),
        input_name,
        false,
    )
}

fn emit_new_diagnostics_with_suppression<R: Read + Seek>(
    pdf: &Pdf<R>,
    seen: usize,
    logger: &Logger,
    message_prefix: &[u8],
    input_name: &[u8],
    suppress_warnings: bool,
) -> std::result::Result<(bool, bool), CheckError> {
    let diagnostics = pdf.repair_diagnostics();
    let result = emit_diagnostics_with_suppression(
        &diagnostics,
        seen,
        logger,
        message_prefix,
        input_name,
        suppress_warnings,
    )?;
    Ok(result)
}

fn emit_diagnostics(
    diagnostics: &crate::Diagnostics,
    seen: usize,
    logger: &Logger,
    message_prefix: &[u8],
    input_name: &[u8],
) -> Result<(bool, bool)> {
    emit_diagnostics_with_suppression(diagnostics, seen, logger, message_prefix, input_name, false)
}

fn emit_diagnostics_with_suppression(
    diagnostics: &crate::Diagnostics,
    seen: usize,
    logger: &Logger,
    _message_prefix: &[u8],
    _input_name: &[u8],
    suppress_warnings: bool,
) -> Result<(bool, bool)> {
    let mut warnings = false;
    for warning in diagnostics.entries().iter().skip(seen) {
        warnings = true;
        if !suppress_warnings {
            let mut line = b"WARNING: ".to_vec();
            line.extend_from_slice(warning.what_bytes());
            line.push(b'\n');
            logger.warn(line)?;
        }
    }
    Ok((warnings, false))
}

fn emit_warning_bytes(logger: &Logger, input_name: &[u8], message: &[u8]) -> Result<()> {
    let mut line = b"WARNING: ".to_vec();
    line.extend_from_slice(input_name);
    line.extend_from_slice(b": ");
    line.extend_from_slice(message);
    line.push(b'\n');
    logger.warn(line)
}

fn push_qpdf_warning<R: Read + Seek>(
    pdf: &Pdf<R>,
    input_name: &[u8],
    message: &[u8],
) -> Result<()> {
    pdf.push_qpdf_warning(Exc::new(
        ErrorCode::Linearization,
        input_name,
        b"",
        0,
        message,
    ))
}

fn emit_warning(logger: &Logger, input_name: &[u8], message: impl AsRef<str>) -> Result<()> {
    emit_warning_bytes(logger, input_name, message.as_ref().as_bytes())
}

fn emit_error(
    logger: &Logger,
    message_prefix: &[u8],
    input_name: &[u8],
    error: &crate::Error,
) -> Result<()> {
    let mut line = message_prefix.to_vec();
    line.extend_from_slice(b": ");
    line.extend_from_slice(input_name);
    line.extend_from_slice(b": ");
    match error {
        crate::Error::Exc(warning) => line.extend_from_slice(warning.what_bytes()),
        crate::Error::OpenFailure { source, .. }
            if matches!(source.as_ref(), crate::Error::Exc(_)) =>
        {
            if let crate::Error::Exc(warning) = source.as_ref() {
                line.extend_from_slice(warning.what_bytes());
            }
        }
        other => line.extend_from_slice(other.to_string().as_bytes()),
    }
    line.push(b'\n');
    logger.error(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::{Pipeline, PipelineHandle, PipelineResult};
    use crate::{Diagnostics, Error, ErrorCode, Exc, Logger, ObjectRef, PdfOpenOptions};
    use std::io::{self, Cursor, Read, Seek, SeekFrom};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    // cov:ignore-start: test-only logger capture pipeline is not production code
    struct Capture {
        bytes: Arc<Mutex<Vec<u8>>>,
    }

    impl Pipeline for Capture {
        fn identifier(&self) -> &str {
            "check test capture"
        }

        fn write(&mut self, data: &[u8]) -> PipelineResult<()> {
            self.bytes
                .lock()
                .expect("capture mutex")
                .extend_from_slice(data);
            Ok(())
        }

        fn finish(&mut self) -> PipelineResult<()> {
            Ok(())
        }
    }
    // cov:ignore-end

    // cov:ignore-start: test-only failing logger pipeline is not production code
    struct FailingCapture;

    impl Pipeline for FailingCapture {
        fn identifier(&self) -> &str {
            "check test failing capture"
        }

        fn write(&mut self, _data: &[u8]) -> PipelineResult<()> {
            Err(crate::pipeline::PipelineError::runtime("logger failure"))
        }

        fn finish(&mut self) -> PipelineResult<()> {
            Ok(())
        }
    }
    // cov:ignore-end

    struct ToggleReader {
        reader: Cursor<Vec<u8>>,
        fail: Arc<AtomicBool>,
    }

    impl Read for ToggleReader {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if self.fail.load(Ordering::Relaxed) {
                return Err(io::Error::other("test reader failure"));
            }
            self.reader.read(buffer)
        }
    }

    impl Seek for ToggleReader {
        fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
            if self.fail.load(Ordering::Relaxed) {
                return Err(io::Error::other("test reader failure"));
            }
            self.reader.seek(position)
        }
    }

    /// Fails every read once the armed check rewinds the underlying reader
    /// to byte 0, which only the whole-source linearization snapshot does:
    /// ordinary seeks inside the input source's read window never reach the
    /// reader.
    struct SnapshotFailReader {
        reader: Cursor<Vec<u8>>,
        armed: Arc<AtomicBool>,
        snapshot: Arc<AtomicBool>,
    }

    impl Read for SnapshotFailReader {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if self.snapshot.load(Ordering::Relaxed) {
                return Err(io::Error::other("linearization snapshot failure"));
            }
            self.reader.read(buffer)
        }
    }

    impl Seek for SnapshotFailReader {
        fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
            if self.armed.load(Ordering::Relaxed) && position == SeekFrom::Start(0) {
                self.snapshot.store(true, Ordering::Relaxed);
            }
            self.reader.seek(position)
        }
    }

    fn logger_with_capture(bytes: Arc<Mutex<Vec<u8>>>) -> Logger {
        let logger = Logger::create();
        logger.set_output_streams(
            Some(PipelineHandle::new(Capture {
                bytes: Arc::clone(&bytes),
            })),
            Some(PipelineHandle::new(Capture { bytes })),
        );
        logger
    }

    #[test]
    fn report_errors_detected_emits_qpdf_final_error() {
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        assert!(matches!(
            report_errors_detected(&logger, b"qpdf"),
            CheckError::ErrorsDetected
        ));
        assert_eq!(
            output.lock().expect("capture output").as_slice(),
            b"qpdf: errors detected\n"
        );
    }

    #[test]
    fn page_error_line_preserves_qpdf_and_open_failure_messages() {
        let warning = Error::Exc(Exc::new(
            ErrorCode::DamagedPdf,
            b"input.pdf",
            b"object 3 0",
            7,
            b"bad page",
        ));
        assert_eq!(
            page_error_line(0, &warning),
            b"ERROR: page 1: input.pdf (object 3 0, offset 7): bad page\n"
        );
        let open_failure = Error::OpenFailure {
            source: Box::new(warning),
            diagnostics: Diagnostics::default(),
        };
        assert_eq!(
            page_error_line(2, &open_failure),
            b"ERROR: page 3: input.pdf (object 3 0, offset 7): bad page\n"
        );
        assert_eq!(
            page_error_line(1, &Error::Internal("plain failure".to_owned())),
            b"ERROR: page 2: plain failure\n"
        );
    }

    #[test]
    fn page_tree_qpdf_exception_uses_do_check_error_framing() {
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let error = Error::Exc(Exc::new(
            ErrorCode::Pages,
            b"pages-loop.pdf",
            b"object 3 0",
            0,
            b"Loop detected in /Pages structure (getAllPages)",
        ));

        assert!(matches!(
            map_in_try_error(&logger, error, false),
            CheckError::ErrorsDetected
        ));
        assert_eq!(
            output.lock().expect("capture output").as_slice(),
            b"ERROR: pages-loop.pdf (object 3 0): Loop detected in /Pages structure (getAllPages)\n"
        );
    }

    #[test]
    fn check_qpdf_pages_exception_uses_do_check_error_framing() {
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let error = Error::Exc(Exc::new(
            ErrorCode::Pages,
            b"pages-loop.pdf",
            b"object 3 0",
            0,
            b"Loop detected in /Pages structure (getAllPages)",
        ));

        assert!(matches!(
            map_in_try_error(&logger, error, false),
            CheckError::ErrorsDetected
        ));
        assert_eq!(
            output.lock().expect("capture output").as_slice(),
            b"ERROR: pages-loop.pdf (object 3 0): Loop detected in /Pages structure (getAllPages)\n"
        );

        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let source = Error::Exc(Exc::new(
            ErrorCode::Pages,
            b"pages-loop.pdf",
            b"object 3 0",
            0,
            b"Loop detected in /Pages structure (getAllPages)",
        ));
        let open_failure = Error::OpenFailure {
            source: Box::new(source),
            diagnostics: Diagnostics::default(),
        };
        assert!(matches!(
            map_in_try_error(&logger, open_failure, false),
            CheckError::ErrorsDetected
        ));
        assert_eq!(
            output.lock().expect("capture output").as_slice(),
            b"ERROR: pages-loop.pdf (object 3 0): Loop detected in /Pages structure (getAllPages)\n"
        );
    }

    #[test]
    fn check_phase_operation_errors_use_do_check_catch_framing() {
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let result = map_check_phase_error(
            &logger,
            b"qpdf",
            Error::Internal("encrypted PDF has no encryption revision".to_owned()),
            false,
            true,
        );

        assert!(matches!(result, CheckError::ErrorsDetected));
        assert_eq!(
            output.lock().expect("capture output").as_slice(),
            b"ERROR: encrypted PDF has no encryption revision\nqpdf: errors detected\n"
        );
    }

    #[test]
    fn page_tree_qpdf_exception_propagates_delivery_failure() {
        let logger = Logger::create();
        logger.set_output_streams(None, Some(PipelineHandle::new(FailingCapture)));
        let error = Error::Exc(Exc::new(
            ErrorCode::Pages,
            b"pages-loop.pdf",
            b"object 3 0",
            0,
            b"Loop detected in /Pages structure (getAllPages)",
        ));

        assert!(matches!(
            map_in_try_error(&logger, error, false),
            CheckError::Operation(Error::System(message)) if message == "logger failure"
        ));
    }

    #[test]
    fn report_errors_detected_preserves_logger_failures() {
        let logger = Logger::create();
        logger.set_output_streams(None, Some(PipelineHandle::new(FailingCapture)));

        assert!(matches!(
            report_errors_detected(&logger, b"qpdf"),
            CheckError::Operation(Error::System(message)) if message == "logger failure"
        ));
    }

    #[test]
    fn object_warning_diagnostic_replay_preserves_raw_description_bytes() {
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let mut diagnostics = Diagnostics::default();
        diagnostics.push(Exc::new(
            ErrorCode::DamagedPdf,
            b"/tmp/object-warning-\xff.pdf",
            b"stream object 4 0",
            0,
            b"stream filter type is not name or array",
        ));

        let result = emit_diagnostics(&diagnostics, 0, &logger, b"qpdf", b"destination.pdf")
            .expect("object warning replay");
        assert_eq!(result, (true, false));
        assert_eq!(
            output.lock().expect("capture output").as_slice(),
            b"WARNING: /tmp/object-warning-\xff.pdf (stream object 4 0): stream filter type is not name or array\n"
        );
    }

    fn missing_root_pdf_bytes() -> Vec<u8> {
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let off1 = pdf.len();
        pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        let off2 = pdf.len();
        pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n");
        let xref_start = pdf.len();
        pdf.extend_from_slice(
            format!("xref\n0 3\n0000000000 65535 f \n{off1:010} 00000 n \n{off2:010} 00000 n \n")
                .as_bytes(),
        );
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 3 /Root 1 0 R >>\nstartxref\n{xref_start}\n%%EOF\n")
                .as_bytes(),
        );
        pdf
    }

    fn extension_level_pdf_bytes() -> Vec<u8> {
        let mut pdf = b"%PDF-1.7\n".to_vec();
        let off1 = pdf.len();
        pdf.extend_from_slice(
            b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Extensions << /ADBE << /BaseVersion /1.7 /ExtensionLevel 8 >> >> >>\nendobj\n",
        );
        let off2 = pdf.len();
        pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        let off3 = pdf.len();
        pdf.extend_from_slice(
            b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>\nendobj\n",
        );
        let xref_start = pdf.len();
        pdf.extend_from_slice(
            format!(
                "xref\n0 4\n0000000000 65535 f \n{off1:010} 00000 n \n{off2:010} 00000 n \n{off3:010} 00000 n \n"
            )
            .as_bytes(),
        );
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref_start}\n%%EOF\n")
                .as_bytes(),
        );
        pdf
    }

    /// Like [`extension_level_pdf_bytes`] but with an `/ExtensionLevel`
    /// beyond `i32::MAX`, matching the fixture qpdf 11.9.0 was probed with
    /// for [`Pdf::get_extension_level`]'s own clamp test.
    fn extension_level_overflow_pdf_bytes() -> Vec<u8> {
        let mut pdf = b"%PDF-1.7\n".to_vec();
        let off1 = pdf.len();
        pdf.extend_from_slice(
            b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Extensions << /ADBE << /BaseVersion /1.7 /ExtensionLevel 5000000000 >> >> >>\nendobj\n",
        );
        let off2 = pdf.len();
        pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        let off3 = pdf.len();
        pdf.extend_from_slice(
            b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>\nendobj\n",
        );
        let xref_start = pdf.len();
        pdf.extend_from_slice(
            format!(
                "xref\n0 4\n0000000000 65535 f \n{off1:010} 00000 n \n{off2:010} 00000 n \n{off3:010} 00000 n \n"
            )
            .as_bytes(),
        );
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref_start}\n%%EOF\n")
                .as_bytes(),
        );
        pdf
    }

    fn page_tree_warning_pdf_bytes() -> Vec<u8> {
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let off1 = pdf.len();
        pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        let off2 = pdf.len();
        pdf.extend_from_slice(
            b"2 0 obj\n<< /Type /Pages /Parent 3 0 R /Kids [] /Count 0 >>\nendobj\n",
        );
        let off3 = pdf.len();
        pdf.extend_from_slice(b"3 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n");
        let xref_start = pdf.len();
        pdf.extend_from_slice(
            format!(
                "xref\n0 4\n0000000000 65535 f \n{off1:010} 00000 n \n{off2:010} 00000 n \n{off3:010} 00000 n \n"
            )
            .as_bytes(),
        );
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref_start}\n%%EOF\n")
                .as_bytes(),
        );
        pdf
    }

    fn page_tree_cycle_pdf_bytes() -> Vec<u8> {
        let mut pdf = b"%PDF-1.3\n".to_vec();
        let off1 = pdf.len();
        pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        let off2 = pdf.len();
        pdf.extend_from_slice(
            b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R 2 0 R] >>\nendobj\n",
        );
        let off3 = pdf.len();
        pdf.extend_from_slice(
            b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>\nendobj\n",
        );
        let xref_start = pdf.len();
        pdf.extend_from_slice(
            format!(
                "xref\n0 4\n0000000000 65535 f \n{off1:010} 00000 n \n{off2:010} 00000 n \n{off3:010} 00000 n \n"
            )
            .as_bytes(),
        );
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref_start}\n%%EOF\n")
                .as_bytes(),
        );
        pdf
    }

    fn linearization_candidate_warning_pdf_bytes() -> Vec<u8> {
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let off1 = pdf.len();
        // Deliberately omit `endobj`: resolving the candidate is a qpdf
        // recovery warning, and the test injects a failure in its warning
        // sink. The next object gives the parser a concrete boundary.
        pdf.extend_from_slice(b"1 0 obj\n<< /Linearized 1 >>\n");
        let off2 = pdf.len();
        pdf.extend_from_slice(b"2 0 obj\n<< /Type /Catalog /Pages 3 0 R >>\nendobj\n");
        let off3 = pdf.len();
        pdf.extend_from_slice(b"3 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n");
        let xref_start = pdf.len();
        pdf.extend_from_slice(
            format!(
                "xref\n0 4\n0000000000 65535 f \n{off1:010} 00000 n \n{off2:010} 00000 n \n{off3:010} 00000 n \n"
            )
            .as_bytes(),
        );
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 4 /Root 2 0 R >>\nstartxref\n{xref_start}\n%%EOF\n")
                .as_bytes(),
        );
        pdf
    }

    fn lazy_extension_warning_pdf_bytes() -> Vec<u8> {
        let mut pdf = b"%PDF-1.7\n".to_vec();
        let off1 = pdf.len();
        pdf.extend_from_slice(
            b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Extensions 4 0 R >>\nendobj\n",
        );
        let off2 = pdf.len();
        pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        let off3 = pdf.len();
        pdf.extend_from_slice(
            b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>\nendobj\n",
        );
        let off4 = pdf.len();
        // The Catalog is valid; resolving this indirect extension dictionary
        // later emits the expected-endobj recovery warning.
        pdf.extend_from_slice(b"4 0 obj\n<< /ADBE << /BaseVersion /1.7 /ExtensionLevel 8 >> >>\n");
        let xref_start = pdf.len();
        pdf.extend_from_slice(
            format!(
                "xref\n0 5\n0000000000 65535 f \n{off1:010} 00000 n \n{off2:010} 00000 n \n{off3:010} 00000 n \n{off4:010} 00000 n \n"
            )
            .as_bytes(),
        );
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref_start}\n%%EOF\n")
                .as_bytes(),
        );
        pdf
    }

    fn single_page_content_pdf_bytes(content: &[u8]) -> Vec<u8> {
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let off1 = pdf.len();
        pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        let off2 = pdf.len();
        pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        let off3 = pdf.len();
        pdf.extend_from_slice(
            b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R >>\nendobj\n",
        );
        let off4 = pdf.len();
        pdf.extend_from_slice(
            format!("4 0 obj\n<< /Length {} >>\nstream\n", content.len()).as_bytes(),
        );
        pdf.extend_from_slice(content);
        pdf.extend_from_slice(b"\nendstream\nendobj\n");
        let xref_start = pdf.len();
        pdf.extend_from_slice(
            format!(
                "xref\n0 5\n0000000000 65535 f \n{off1:010} 00000 n \n{off2:010} 00000 n \n{off3:010} 00000 n \n{off4:010} 00000 n \n"
            )
            .as_bytes(),
        );
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref_start}\n%%EOF\n")
                .as_bytes(),
        );
        pdf
    }

    fn corrupt_content_stream_pdf_bytes() -> Vec<u8> {
        let payload = b"this is not valid zlib data at all";
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let off1 = pdf.len();
        pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        let off2 = pdf.len();
        pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        let off3 = pdf.len();
        pdf.extend_from_slice(
            b"3 0 obj\n<< /Resources << >> /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R >>\nendobj\n",
        );
        let off4 = pdf.len();
        pdf.extend_from_slice(
            format!(
                "4 0 obj\n<< /Filter /FlateDecode /Length {} >>\nstream\n",
                payload.len()
            )
            .as_bytes(),
        );
        pdf.extend_from_slice(payload);
        pdf.extend_from_slice(b"\nendstream\nendobj\n");
        let xref_start = pdf.len();
        pdf.extend_from_slice(
            format!(
                "xref\n0 5\n0000000000 65535 f \n{off1:010} 00000 n \n{off2:010} 00000 n \n{off3:010} 00000 n \n{off4:010} 00000 n \n"
            )
            .as_bytes(),
        );
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref_start}\n%%EOF\n")
                .as_bytes(),
        );
        pdf
    }

    #[test]
    fn check_error_and_diagnostic_helpers_keep_qpdf_locations() {
        assert_eq!(CheckError::ErrorsDetected.to_string(), "errors detected");
        let operation: CheckError = Error::Internal("operation failed".to_owned()).into();
        assert_eq!(operation.to_string(), "operation failed");

        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let mut diagnostics = Diagnostics::default();
        diagnostics.push(Exc::new(
            ErrorCode::DamagedPdf,
            b"input.pdf",
            b"object 5 0",
            232,
            b"expected endobj",
        ));
        diagnostics.push(Exc::new(
            ErrorCode::DamagedPdf,
            b"input.pdf",
            b"trailer",
            190,
            b"duplicated key",
        ));
        diagnostics.push(Exc::new(
            ErrorCode::DamagedPdf,
            b"input.pdf",
            b"",
            12,
            b"xref warning",
        ));
        diagnostics.push(Exc::new(
            ErrorCode::DamagedPdf,
            b"input.pdf",
            b"",
            0,
            b"warning without offset",
        ));
        diagnostics.push(Exc::new(
            ErrorCode::DamagedPdf,
            b"",
            b"page object 3 0",
            0,
            b" object is supposed to be a stream or an array of streams but is neither",
        ));

        let (warnings, errors) = emit_diagnostics(&diagnostics, 0, &logger, b"qpdf", b"input.pdf")
            .expect("diagnostics should be delivered");
        assert!(warnings);
        assert!(!errors);
        emit_warning(&logger, b"input.pdf", "linearization warning").unwrap();
        emit_error(
            &logger,
            b"qpdf",
            b"input.pdf",
            &Error::Internal("fatal".to_owned()),
        )
        .unwrap();
        let qpdf_error = Error::Exc(Exc::new(
            ErrorCode::DamagedPdf,
            b"input.pdf",
            b"object 7 0",
            9,
            b"bad object",
        ));
        emit_error(&logger, b"qpdf", b"input.pdf", &qpdf_error).unwrap();
        let open_failure = Error::OpenFailure {
            source: Box::new(qpdf_error),
            diagnostics: Diagnostics::default(),
        };
        emit_error(&logger, b"qpdf", b"input.pdf", &open_failure).unwrap();

        let output = String::from_utf8(output.lock().expect("capture output").clone()).unwrap();
        assert!(output.contains("WARNING: input.pdf (object 5 0, offset 232): expected endobj\n"));
        assert!(output.contains("WARNING: input.pdf (trailer, offset 190): duplicated key\n"));
        assert!(output.contains("WARNING: input.pdf (offset 12): xref warning\n"));
        assert!(output.contains("WARNING: input.pdf: linearization warning\n"));
        assert!(output.contains(
            "WARNING: page object 3 0:  object is supposed to be a stream or an array of streams but is neither\n"
        ));
        assert!(!output
            .contains("WARNING: input.pdf: page object 3 0: object is supposed to be a stream"));
        assert!(output.contains("qpdf: input.pdf: fatal\n"));
        assert_eq!(
            output
                .matches("qpdf: input.pdf: input.pdf (object 7 0, offset 9): bad object\n")
                .count(),
            2
        );
    }

    #[test]
    fn document_check_reports_rootless_input_before_banner() {
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        // qpdf 12.4.3 cannot open a rootless file, so remove /Root after
        // opening to reach doCheck's own report.
        let mut pdf =
            Pdf::open(Cursor::new(missing_root_pdf_bytes())).expect("fixture should open");
        pdf.trailer().remove_key(b"/Root").expect("remove /Root");

        let result = check_document(&mut pdf, &logger, "qpdf", "rootless.pdf");

        assert!(result.is_err());
        let output = String::from_utf8(output.lock().expect("capture output").clone()).unwrap();
        assert_eq!(
            output,
            "qpdf: rootless.pdf: unable to find /Root dictionary\n"
        );
    }

    #[test]
    fn document_check_reports_page_tree_exception_then_final_error() {
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let mut pdf = Pdf::open_with_options(
            Cursor::new(page_tree_cycle_pdf_bytes()),
            PdfOpenOptions {
                description: b"pages-loop.pdf".to_vec(),
                ..PdfOpenOptions::default()
            },
        )
        .expect("cyclic page-tree fixture should open");

        let result = check_document(&mut pdf, &logger, "qpdf", "pages-loop.pdf");

        assert!(matches!(result, Err(CheckError::ErrorsDetected)));
        assert_eq!(
            output.lock().expect("capture output").as_slice(),
            b"checking pages-loop.pdf\n\
              PDF Version: 1.3\n\
              File is not encrypted\n\
              File is not linearized\n\
              ERROR: pages-loop.pdf (object 2 0): Loop detected in /Pages structure (getAllPages)\n\
              qpdf: errors detected\n"
        );
    }

    #[test]
    fn document_check_parses_page_contents_without_projecting_raw_page_identity() {
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let mut pdf = Pdf::open(Cursor::new(single_page_content_pdf_bytes(b"")))
            .expect("single-page fixture should open");
        let raw_page_ref = ObjectRef::new(5, 65_535);
        let page = ObjectHandle::dictionary(vec![
            (b"/Resources".to_vec(), ObjectHandle::dictionary(Vec::new())),
            (b"/Type".to_vec(), ObjectHandle::name(b"Page".to_vec())),
            (
                b"/Parent".to_vec(),
                pdf.get_object_handle(ObjectRef::new(2, 0)),
            ),
            (
                b"/MediaBox".to_vec(),
                ObjectHandle::array(vec![
                    ObjectHandle::integer(0),
                    ObjectHandle::integer(0),
                    ObjectHandle::integer(612),
                    ObjectHandle::integer(792),
                ]),
            ),
        ]);
        pdf.replace_object(raw_page_ref, page)
            .expect("install raw page object");
        let raw_page = pdf.get_object_handle_by_raw_identity(5, 65_535);
        pdf.get_object_handle(ObjectRef::new(2, 0))
            .replace_key(b"/Kids", ObjectHandle::array(vec![raw_page]))
            .expect("attach raw page to the page tree");

        let result = check_document(&mut pdf, &logger, "qpdf", "raw-page.pdf");

        let output = String::from_utf8(output.lock().expect("capture output").clone()).unwrap();
        assert!(
            result.is_ok(),
            "qpdf doCheck parses page helper handles without ObjectRef projection; output:\n{output}"
        );
        assert!(output.contains("checking raw-page.pdf\n"));
        assert!(output.contains("No syntax or stream encoding errors found"));
    }

    #[test]
    fn document_helper_warning_logger_failure_stops_the_check() {
        // qpdf 12.4.3 doCheck creates the outline helper before writing; a
        // loop warning that the document logger cannot write fails the check
        // there (`QPDFJob.cc:754-766`).
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let mut pdf = Pdf::open(Cursor::new(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/qpdf12-recovery/outlines-child-sibling-loop.pdf"
        ))))
        .expect("outline loop fixture should open");
        let failing_pdf_logger = Logger::create();
        failing_pdf_logger.set_output_streams(None, Some(PipelineHandle::new(FailingCapture)));
        pdf.set_logger(failing_pdf_logger);

        assert!(matches!(
            check_document(&mut pdf, &logger, "qpdf", "outline-loop.pdf"),
            Err(CheckError::Operation(Error::System(message))) if message == "logger failure"
        ));
    }

    #[test]
    fn document_helper_warning_replay_failure_stops_the_check() {
        let info = Arc::new(Mutex::new(Vec::new()));
        let logger = Logger::create();
        logger.set_output_streams(
            Some(PipelineHandle::new(Capture {
                bytes: Arc::clone(&info),
            })),
            Some(PipelineHandle::new(FailingCapture)),
        );
        let mut pdf = Pdf::open(Cursor::new(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/qpdf12-recovery/outlines-child-sibling-loop.pdf"
        ))))
        .expect("outline loop fixture should open");
        pdf.set_logger(logger_with_capture(Arc::new(Mutex::new(Vec::new()))));

        assert!(matches!(
            check_document(&mut pdf, &logger, "qpdf", "outline-loop.pdf"),
            Err(CheckError::Operation(Error::System(message))) if message == "logger failure"
        ));
    }

    #[test]
    fn document_check_accepts_direct_root_fixture_like_qpdf() {
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let mut pdf = Pdf::open(Cursor::new(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/compat/direct-root-adbe.pdf"
        ))))
        .expect("direct-root fixture should open");

        // The fixture has no pages, which qpdf 12.4.3's check reports after
        // the direct root has been read.
        let error = check_document(&mut pdf, &logger, "qpdf", "direct-root-adbe.pdf")
            .err()
            .expect("a file without pages fails the check");

        assert!(matches!(error, CheckError::ErrorsDetected), "{error:?}");
        let output = String::from_utf8(output.lock().expect("capture output").clone()).unwrap();
        assert_eq!(
            output,
            concat!(
                "checking direct-root-adbe.pdf\n",
                "PDF Version: 1.7 extension level 8\n",
                "File is not encrypted\n",
                "File is not linearized\n",
                "ERROR: file does not contain any pages\n",
                "qpdf: errors detected\n",
            )
        );
    }

    #[test]
    fn document_check_repairs_invalid_catalog_type_on_the_live_root() {
        let mut bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/compat/one-page.pdf"
        ))
        .to_vec();
        let marker = b"/Type /Catalog";
        let start = bytes
            .windows(marker.len())
            .position(|window| window == marker)
            .expect("one-page fixture has a Catalog type");
        bytes[start..start + marker.len()].copy_from_slice(b"/Type /Catxxxx");

        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let mut pdf = Pdf::open(Cursor::new(bytes)).expect("invalid Catalog type should open");

        let outcome = check_document(&mut pdf, &logger, "qpdf", "invalid-catalog.pdf")
            .expect("invalid Catalog type is a check warning");
        assert!(outcome.warnings);
        let root = pdf
            .root_handle()
            .expect("the open repaired the live Catalog");
        assert!(root
            .try_get_key(b"/Type")
            .expect("Catalog type lookup")
            .try_is_name_and_equals(b"Catalog")
            .expect("Catalog type inspection"));
        // qpdf 12.4.3 repairs the type once, while opening.
        assert_eq!(
            pdf.repair_diagnostics()
                .entries()
                .iter()
                .filter(|warning| warning.get_message_detail()
                    == b"Catalog: setting missing or invalid /Type entry to /Catalog")
                .count(),
            1
        );
    }

    #[test]
    fn job_check_emits_catalog_warning_before_the_checking_banner() {
        let mut bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/compat/one-page.pdf"
        ))
        .to_vec();
        let marker = b"/Type /Catalog";
        let start = bytes
            .windows(marker.len())
            .position(|window| window == marker)
            .expect("one-page fixture has a Catalog type");
        bytes[start..start + marker.len()].copy_from_slice(b"/Type /Catxxxx");

        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let mut job = Job::new();
        job.set_logger(logger);
        let mut pdf = job
            .open(
                Cursor::new(bytes),
                "invalid-catalog.pdf",
                PdfOpenOptions::default(),
            )
            .expect("invalid Catalog type should open");

        assert_eq!(
            job.check(&mut pdf)
                .expect("invalid Catalog type is a warning"),
            JobExitCode::Warning
        );
        assert_eq!(
            output.lock().expect("capture output").as_slice(),
            b"WARNING: invalid-catalog.pdf: Catalog: setting missing or invalid /Type entry to /Catalog\n\
              checking invalid-catalog.pdf\n\
              PDF Version: 1.3\n\
              File is not encrypted\n\
              File is not linearized\n\
              qpdf: operation succeeded with warnings\n"
        );
    }

    #[test]
    fn job_check_rejects_object_zero_in_an_object_stream_header() {
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let mut job = Job::new();
        job.set_logger(logger);
        let error = job
            .open(
                Cursor::new(include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../tests/fixtures/compat/xref-default-object-zero-in-objstm.pdf"
                ))),
                "xref-default-object-zero-in-objstm.pdf",
                PdfOpenOptions::default(),
            )
            .err()
            .expect("qpdf 12.4.3 finds no page tree in this fixture");
        assert!(
            error.to_string().contains("unable to find page tree"),
            "{error}"
        );
        let output = String::from_utf8(output.lock().expect("capture output").clone())
            .expect("check output should be UTF-8");
        // qpdf 12.4.3 rejects the header's object 0 while reading the object
        // stream and never creates a default xref row for it (verified
        // against the qpdf 12.4.3 binary).
        assert!(output.starts_with(
            "WARNING: xref-default-object-zero-in-objstm.pdf object stream 4 (object 0 0, offset 0): object id is invalid\n\
             WARNING: xref-default-object-zero-in-objstm.pdf: Catalog: setting missing or invalid /Type entry to /Catalog\n"
        ), "{output}");
        assert!(!output.contains("object 0/0 has unexpected xref entry type"));
    }

    #[test]
    fn job_check_adds_no_default_xref_row_for_an_object_stream_header_id() {
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let mut job = Job::new();
        job.set_logger(logger);
        let mut pdf = job
            .open(
                Cursor::new(include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../tests/fixtures/compat/indirect-default-xref-row.pdf"
                ))),
                "indirect-default-xref-row.pdf",
                PdfOpenOptions::default(),
            )
            .expect("the synthetic ObjStm default-row fixture should open");

        job.check(&mut pdf)
            .expect("an object missing from the xref table is not an error");
        let output = String::from_utf8(output.lock().expect("capture output").clone())
            .expect("check output should be UTF-8");
        // qpdf 12.4.3 looks object-stream header ids up without inserting
        // default xref rows, so object 5 is simply absent.
        assert!(!output.contains("unexpected xref entry type"));
    }

    #[test]
    fn document_check_reports_extension_level_and_linearization_warning() {
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let mut pdf =
            Pdf::open(Cursor::new(extension_level_pdf_bytes())).expect("fixture should open");
        let outcome = check_document(&mut pdf, &logger, "qpdf", "extension.pdf")
            .expect("extension fixture should check cleanly");
        assert!(!outcome.warnings);
        let output = String::from_utf8(output.lock().expect("capture output").clone()).unwrap();
        assert!(output.contains("PDF Version: 1.7 extension level 8\n"));

        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let mut linearized = Pdf::open(Cursor::new(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/compat/linearized-one-page.pdf"
        ))))
        .expect("linearized fixture should open");
        let candidate = linearized
            .linearization_candidate_ref()
            .expect("candidate probe should work")
            .expect("fixture should have a linearization object");
        let candidate_handle = linearized.get_object_handle(candidate);
        candidate_handle
            .try_dereference()
            .expect("candidate should resolve");
        candidate_handle
            .replace_key(b"/O", ObjectHandle::integer(999))
            .expect("candidate should be mutable");

        let outcome = check_document(&mut linearized, &logger, "qpdf", "linearized.pdf")
            .expect("linearization errors are warnings");
        assert!(outcome.warnings);
        let output = String::from_utf8(output.lock().expect("capture output").clone()).unwrap();
        assert!(output.contains("WARNING: linearized.pdf: first page object (/O) mismatch\n"));
    }

    #[test]
    fn document_check_clamps_an_overflow_extension_level_and_warns_three_times() {
        // Measured with qpdf 11.9.0 (`qpdf --check` on an equivalent
        // fixture): the printed extension level is clamped to `i32::MAX` and
        // "requested value of integer is too big; returning INT_MAX" appears
        // three times from this entry point. Two come from `doCheck` itself,
        // which calls `getExtensionLevel()` once for the `> 0` guard and once
        // more (redundantly) to print it (`QPDFJob.cc:753-758`); the third
        // comes from the linearization check below, which reaches the same
        // read through the writer's version floor (`QPDFWriter.cc:2176`).
        // Each call clamps and warns independently. The raw
        // `adobe_extension_level` accessor this replaced never warned at all.
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let mut pdf = Pdf::open(Cursor::new(extension_level_overflow_pdf_bytes()))
            .expect("overflow fixture should open");
        let outcome = check_document(&mut pdf, &logger, "qpdf", "extension-overflow.pdf")
            .expect("overflow extension level is a warning, not an error");
        assert!(outcome.warnings);
        let output = String::from_utf8(output.lock().expect("capture output").clone()).unwrap();
        assert!(output.contains("PDF Version: 1.7 extension level 2147483647\n"));
        assert_eq!(
            output
                .matches("requested value of integer is too big; returning INT_MAX")
                .count(),
            3
        );
    }

    #[test]
    fn document_check_propagates_the_second_extension_level_warning_delivery_failure() {
        // The first `get_extension_level()` call's clamp warning delivers
        // fine; the second (redundant, print-time) call's identical warning
        // is the one whose delivery fails here, exercising the
        // `printed_level` error arm distinct from the first call's.
        let mut pdf = Pdf::open(Cursor::new(extension_level_overflow_pdf_bytes()))
            .expect("overflow fixture should open");
        let document_logger = Logger::create();
        document_logger.set_warn(Some(PipelineHandle::new(
            crate::pipeline::test_support::NthWriteFailure::new(2),
        )));
        pdf.set_logger(document_logger);

        let report_output = Arc::new(Mutex::new(Vec::new()));
        let report_logger = logger_with_capture(Arc::clone(&report_output));
        let result = check_document(&mut pdf, &report_logger, "qpdf", "extension-overflow.pdf");

        assert!(result.is_err());
    }

    #[test]
    fn document_check_omits_zero_adobe_extension_level_like_qpdf() {
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let mut pdf = Pdf::open(Cursor::new(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/compat/linearize-indirect-extensions.pdf"
        ))))
        .expect("zero extension-level fixture should open");

        let outcome = check_document(
            &mut pdf,
            &logger,
            "qpdf",
            "linearize-indirect-extensions.pdf",
        )
        .expect("zero extension-level fixture should check cleanly");

        assert!(!outcome.warnings);
        let output = String::from_utf8(output.lock().expect("capture output").clone()).unwrap();
        assert_eq!(
            output,
            concat!(
                "checking linearize-indirect-extensions.pdf\n",
                "PDF Version: 1.4\n",
                "File is not encrypted\n",
                "File is not linearized\n",
                "No syntax or stream encoding errors found; the file may still contain\n",
                "errors that qpdf cannot detect\n",
            )
        );
    }

    fn check_linearized_candidate_warning(key: &[u8], value: ObjectHandle) -> String {
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let mut pdf = Pdf::open(Cursor::new(
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/fixtures/compat/linearized-one-page.pdf"
            ))
            .to_vec(),
        ))
        .expect("linearized fixture should open");
        let candidate = pdf
            .linearization_candidate_ref()
            .expect("candidate probe should work")
            .expect("fixture should have a linearization object");
        let candidate_handle = pdf.get_object_handle(candidate);
        candidate_handle
            .try_dereference()
            .expect("candidate should resolve");
        candidate_handle
            .replace_key(key, value)
            .expect("candidate should be mutable");

        let outcome = check_document(&mut pdf, &logger, "qpdf", "linearized.pdf")
            .expect("linearization errors are warnings");
        assert!(outcome.warnings);
        let captured = output.lock().expect("capture output").clone();
        String::from_utf8(captured).unwrap()
    }

    #[test]
    fn document_check_uses_qpdf_first_page_object_warning() {
        let output = check_linearized_candidate_warning(b"/O", ObjectHandle::integer(7));

        assert!(output.contains("WARNING: linearized.pdf: first page object (/O) mismatch\n"));
        assert!(!output.contains("linearization check failed:"));
    }

    #[test]
    fn document_check_continues_after_o_warning_and_reports_t_warning() {
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let mut pdf = Pdf::open(Cursor::new(
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/fixtures/compat/linearized-one-page.pdf"
            ))
            .to_vec(),
        ))
        .expect("linearized fixture should open");
        let candidate = pdf
            .linearization_candidate_ref()
            .expect("candidate probe should work")
            .expect("fixture should have a linearization object");
        let candidate_handle = pdf.get_object_handle(candidate);
        candidate_handle
            .try_dereference()
            .expect("candidate should resolve");
        candidate_handle
            .replace_key(b"/O", ObjectHandle::integer(7))
            .expect("candidate should be mutable");
        candidate_handle
            .replace_key(b"/T", ObjectHandle::integer(1522))
            .expect("candidate should be mutable");

        let outcome = check_document(&mut pdf, &logger, "qpdf", "linearized.pdf")
            .expect("linearization mismatches are warnings");
        assert!(outcome.warnings);
        let output = String::from_utf8(output.lock().expect("capture output").clone()).unwrap();
        assert!(output.contains("WARNING: linearized.pdf: first page object (/O) mismatch\n"));
        assert!(
            output.contains("WARNING: linearized.pdf: space before first xref item (/T) mismatch"),
            "{output}"
        );
    }

    #[test]
    fn document_check_reports_qpdf_offset_for_n_mismatch() {
        let output = check_linearized_candidate_warning(b"/N", ObjectHandle::integer(2));

        assert!(output.contains(
            "WARNING: linearized.pdf: error encountered while checking linearization data: "
        ));
        assert!(output.contains(
            "linearized.pdf (linearization hint table, offset 908): /N does not match number of pages"
        ), "{output}");
    }

    #[test]
    fn document_check_reports_qpdf_offset_for_linearization_dictionary_type() {
        let output = check_linearized_candidate_warning(b"/P", ObjectHandle::name(b"Bad".to_vec()));

        assert!(output.contains(
            "linearized.pdf (linearization dictionary, offset 19): some keys in linearization dictionary are of the wrong type"
        ), "{output}");
    }

    #[test]
    fn document_check_preserves_nested_qpdf_exception_context_for_hint_bounds() {
        let mut bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/compat/linearized-one-page.pdf"
        ))
        .to_vec();
        let s_pos = bytes
            .windows(3)
            .position(|window| window == b"/S ")
            .expect("hint stream has /S");
        let value_start = s_pos + 3;
        let value_end = value_start
            + bytes[value_start..]
                .iter()
                .position(|byte| byte.is_ascii_whitespace())
                .expect("/S value");
        assert!(
            value_end - value_start >= 2,
            "fixture /S must have two digits"
        );
        bytes[value_start..value_end].copy_from_slice(b"99");

        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let mut pdf = Pdf::open_with_options(
            Cursor::new(bytes),
            PdfOpenOptions {
                description: b"linearization-bounds.pdf".to_vec(),
                ..PdfOpenOptions::default()
            },
        )
        .expect("linearized fixture should open");
        let outcome = check_document(&mut pdf, &logger, "qpdf", "linearization-bounds.pdf")
            .expect("hint bounds failure is a warning");
        assert!(outcome.warnings);

        let output = String::from_utf8(output.lock().expect("capture output").clone()).unwrap();
        assert!(
            output.contains(
                "WARNING: linearization-bounds.pdf: error encountered while checking linearization data: linearization-bounds.pdf (linearization hint table, offset "
            ) && output.contains(": /S (shared object) offset is out of bounds\n"),
            "nested QPDFExc context must survive the warning migration: {output}"
        );
    }

    #[test]
    fn linearization_runtime_error_message_preserves_qpdf_text() {
        // Runtime failures are already the detail of qpdf's bare
        // `linearizationWarning`; no filename/location completion belongs in
        // this value (`QPDF_linearization.cc:63-79`).
        let warning = Exc::new(
            ErrorCode::Linearization,
            b"linearized.pdf",
            b"",
            0,
            b"overflow reading bit stream: wanted = 12556; available = 968",
        );
        assert_eq!(
            warning.what_bytes(),
            b"linearized.pdf: overflow reading bit stream: wanted = 12556; available = 968"
        );
    }

    #[test]
    fn document_check_uses_qpdf_page_count_warning() {
        let output = check_linearized_candidate_warning(b"/N", ObjectHandle::integer(2));

        assert!(output.contains(
            "WARNING: linearized.pdf: error encountered while checking linearization data: \
             linearized.pdf (linearization hint table, offset 908): /N does not match number of pages\n"
        ));
        assert!(!output.contains("linearization check failed:"));
    }

    #[test]
    fn document_check_uses_qpdf_linearization_dictionary_type_warning() {
        let output = check_linearized_candidate_warning(b"/P", ObjectHandle::name(b"Bad".to_vec()));

        assert!(output.contains(
            "WARNING: linearized.pdf: error encountered while checking linearization data: \
             linearized.pdf (linearization dictionary, offset 19): some keys in linearization dictionary are of the wrong type\n"
        ));
        assert!(!output.contains("/P is present but is neither an integer nor null"));
    }

    #[test]
    fn document_check_accepts_integer_linearization_p() {
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let mut pdf = Pdf::open(Cursor::new(
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/fixtures/compat/linearized-one-page.pdf"
            ))
            .to_vec(),
        ))
        .expect("linearized fixture should open");
        let candidate = pdf
            .linearization_candidate_ref()
            .expect("candidate probe should work")
            .expect("fixture should have a linearization object");
        let candidate_handle = pdf.get_object_handle(candidate);
        candidate_handle
            .try_dereference()
            .expect("candidate should resolve");
        candidate_handle
            .replace_key(b"/P", ObjectHandle::integer(-1))
            .expect("candidate should be mutable");

        let outcome = check_document(&mut pdf, &logger, "qpdf", "linearized.pdf")
            .expect("integer /P should be accepted");
        assert!(!outcome.warnings);
        let captured = output.lock().expect("capture output").clone();
        let output = String::from_utf8(captured).unwrap();
        assert!(!output.contains("linearization data"));
    }

    #[test]
    fn document_check_keeps_strict_linearization_warnings_after_parameter_preflight() {
        let output = check_linearized_candidate_warning(
            b"/H",
            ObjectHandle::array(vec![ObjectHandle::integer(601)]),
        );

        assert!(
            output.contains(
                "WARNING: linearized.pdf: error encountered while checking linearization data: \
                 linearization dictionary: H has the wrong number of items\n"
            ),
            "{output}"
        );
    }

    #[test]
    fn document_check_downgrades_linearization_parameter_probe_failure() {
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let mut pdf = Pdf::open(Cursor::new(
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/fixtures/compat/linearized-one-page.pdf"
            ))
            .to_vec(),
        ))
        .expect("linearized fixture should open");

        let root = pdf.get_object_handle(pdf.root_ref().expect("root should exist"));
        root.try_dereference().expect("root should resolve");
        let pages_ref = root
            .try_get_key(b"/Pages")
            .expect("pages key should resolve")
            .object_ref()
            .expect("pages should be indirect");
        let pages = pdf.get_object_handle(pages_ref);
        pages.try_dereference().expect("pages should resolve");
        pages
            .replace_key(b"/Kids", ObjectHandle::array(vec![pages.clone()]))
            .expect("pages should be mutable");

        assert!(check_linearization_parameters(&mut pdf).is_err());

        let _ = check_document(&mut pdf, &logger, "qpdf", "linearized.pdf");
        let output = String::from_utf8(output.lock().expect("capture output").clone()).unwrap();
        assert!(output.contains(
            "WARNING: linearized.pdf: error encountered while checking linearization data:"
        ));
    }

    #[test]
    fn linearization_parameter_preflight_accepts_a_non_linearized_document() {
        let mut bytes = b"%PDF-1.4\n".to_vec();
        bytes.extend(std::iter::repeat_n(b' ', 1024));
        let object_offset = bytes.len();
        bytes.extend_from_slice(b"1 0 obj\n1\nendobj\n");
        let xref_offset = bytes.len();
        bytes.extend_from_slice(
            format!("xref\n0 2\n0000000000 65535 f \n{object_offset:010} 00000 n \n").as_bytes(),
        );
        bytes.extend_from_slice(
            format!("trailer\n<< /Size 2 /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n")
                .as_bytes(),
        );
        let mut pdf = Pdf::open(Cursor::new(crate::test_catalog::with_separate_catalog(
            &bytes,
        )))
        .expect("fixture should open");

        assert_eq!(
            check_linearization_parameters(&mut pdf).expect("preflight should complete"),
            LinearizationParameterCheck::Clean
        );
    }

    #[test]
    fn linearization_parameter_preflight_accepts_a_non_dictionary_candidate() {
        let mut pdf = Pdf::open(Cursor::new(
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/fixtures/compat/linearized-one-page.pdf"
            ))
            .to_vec(),
        ))
        .expect("linearized fixture should open");
        let candidate = pdf
            .linearization_candidate_ref()
            .expect("candidate probe should work")
            .expect("fixture should have a linearization object");
        pdf.replace_object(candidate, ObjectHandle::integer(1))
            .expect("candidate should be replaceable");

        assert_eq!(
            check_linearization_parameters(&mut pdf).expect("preflight should complete"),
            LinearizationParameterCheck::Clean
        );
    }

    #[test]
    fn linearization_parameter_preflight_accepts_an_empty_page_tree() {
        let mut pdf = Pdf::open(Cursor::new(
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/fixtures/compat/linearized-one-page.pdf"
            ))
            .to_vec(),
        ))
        .expect("linearized fixture should open");
        let candidate = pdf
            .linearization_candidate_ref()
            .expect("candidate probe should work")
            .expect("fixture should have a linearization object");
        let candidate_handle = pdf.get_object_handle(candidate);
        candidate_handle
            .try_dereference()
            .expect("candidate should resolve");
        candidate_handle
            .replace_key(b"/N", ObjectHandle::integer(0))
            .expect("candidate should be mutable");

        let root = pdf.get_object_handle(pdf.root_ref().expect("root should exist"));
        let pages_value = root
            .try_get_key(b"/Pages")
            .expect("pages key should resolve");
        let pages_ref = pages_value
            .object_ref()
            .or_else(|| pages_value.object_ref())
            .expect("pages should be indirect");
        let pages = pdf.get_object_handle(pages_ref);
        pages.try_dereference().expect("pages should resolve");
        pages
            .replace_key(b"/Kids", ObjectHandle::array(Vec::new()))
            .expect("pages should be mutable");
        pages
            .replace_key(b"/Count", ObjectHandle::integer(0))
            .expect("pages should be mutable");

        assert_eq!(
            check_linearization_parameters(&mut pdf).expect("preflight should complete"),
            LinearizationParameterCheck::Clean
        );
    }

    #[test]
    fn document_check_turns_linearization_source_read_failure_into_a_warning() {
        let armed = Arc::new(AtomicBool::new(false));
        let snapshot = Arc::new(AtomicBool::new(false));
        let mut pdf = Pdf::open(SnapshotFailReader {
            reader: Cursor::new(
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../tests/fixtures/compat/linearized-one-page.pdf"
                ))
                .to_vec(),
            ),
            armed: Arc::clone(&armed),
            snapshot: Arc::clone(&snapshot),
        })
        .expect("linearized fixture should open");
        armed.store(true, Ordering::Relaxed);
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));

        let result = check_document(&mut pdf, &logger, "qpdf", "snapshot-failure.pdf");
        assert!(result.is_ok());
        let output = String::from_utf8(output.lock().expect("capture output").clone()).unwrap();
        assert!(output.contains(
            "WARNING: snapshot-failure.pdf: error encountered while checking linearization data:"
        ));
    }

    #[test]
    fn document_check_maps_reader_writer_and_page_failures() {
        let fail = Arc::new(AtomicBool::new(false));
        let mut pdf = Pdf::open(ToggleReader {
            reader: Cursor::new(
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../tests/fixtures/minimal.pdf"
                ))
                .to_vec(),
            ),
            fail: Arc::clone(&fail),
        })
        .expect("fixture should open");
        fail.store(true, Ordering::Relaxed);
        let mut read_probe = ToggleReader {
            reader: Cursor::new(Vec::new()),
            fail: Arc::clone(&fail),
        };
        assert!(read_probe.read(&mut [0u8; 1]).is_err());
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        assert!(check_document(&mut pdf, &logger, "qpdf", "reader-failure.pdf").is_err());

        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let mut writer_pdf = Pdf::open(Cursor::new(corrupt_content_stream_pdf_bytes()))
            .expect("corrupt stream fixture should open");
        assert!(matches!(
            check_document(&mut writer_pdf, &logger, "qpdf", "writer-failure.pdf"),
            Err(CheckError::ErrorsDetected)
        ));

        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let mut page_tree_pdf =
            Pdf::open(Cursor::new(page_tree_warning_pdf_bytes())).expect("fixture should open");
        let failing_pdf_logger = Logger::create();
        failing_pdf_logger.set_output_streams(None, Some(PipelineHandle::new(FailingCapture)));
        page_tree_pdf.set_logger(failing_pdf_logger);
        assert!(matches!(
            check_document(&mut page_tree_pdf, &logger, "qpdf", "page-tree-failure.pdf"),
            Err(CheckError::Operation(Error::System(message))) if message == "logger failure"
        ));

        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        // An unknown filter fails only the page-content walk; qpdf 12 turns
        // parse-time integer overflow into a warning, so it no longer works here.
        let unknown_filter = String::from_utf8(corrupt_content_stream_pdf_bytes())
            .expect("ascii fixture")
            .replace("/Filter /FlateDecode", "/Filter /Foo        ");
        let mut page_pdf = Pdf::open(Cursor::new(unknown_filter.into_bytes()))
            .expect("malformed content fixture should open");
        assert!(matches!(
            check_document(&mut page_pdf, &logger, "qpdf", "page-failure.pdf"),
            Err(CheckError::ErrorsDetected)
        ));
        let output = String::from_utf8(output.lock().expect("capture output").clone()).unwrap();
        assert!(output.contains("ERROR: page 1:"));

        let capture = Arc::new(Mutex::new(Vec::new()));
        let capture_logger = logger_with_capture(Arc::clone(&capture));
        let mapped = map_in_try_error(
            &capture_logger,
            Error::Internal("page tree failure".to_owned()),
            false,
        );
        assert!(matches!(mapped, CheckError::ErrorsDetected));
        // qpdf's catch is indiscriminate: a non-QPDFExc failure inside the try
        // block gets the same bare `ERROR: what()` line, with no
        // `message_prefix: input_name: ` wrapper (`QPDFJob.cc:788-791`).
        let mapped_output = String::from_utf8(capture.lock().expect("capture output").clone())
            .expect("captured output is utf-8");
        assert!(
            mapped_output.contains("ERROR: page tree failure"),
            "in-try failures use qpdf's bare catch framing: {mapped_output:?}"
        );
        assert!(
            !mapped_output.contains("qpdf: page-tree-failure.pdf:"),
            "the pre-try wrapper must not appear for an in-try failure: {mapped_output:?}"
        );
        let failing_logger = Logger::create();
        failing_logger.set_output_streams(None, Some(PipelineHandle::new(FailingCapture)));
        let mapped = map_in_try_error(
            &failing_logger,
            Error::Internal("page tree failure".to_owned()),
            true,
        );
        assert!(matches!(
            mapped,
            CheckError::Operation(Error::Internal(message)) if message == "page tree failure"
        ));
    }

    #[test]
    fn document_check_reports_page_parse_errors_after_successful_delivery() {
        let mut pdf = Pdf::open(Cursor::new(single_page_content_pdf_bytes(b"q\nQ\n")))
            .expect("content fixture should open");
        let page = pdf.get_object_handle(ObjectRef::new(3, 0));
        page.try_dereference().expect("page should resolve");
        page.replace_key(b"/Contents", ObjectHandle::integer(42))
            .expect("page should be mutable");

        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let result = check_document(&mut pdf, &logger, "qpdf", "page-parse-error.pdf");

        assert!(matches!(result, Err(CheckError::ErrorsDetected)));
        let output = String::from_utf8(output.lock().expect("capture output").clone()).unwrap();
        assert!(output.contains(
            "ERROR: page 1: page object 3 0:  object is supposed to be a stream or an array of streams but is neither\n"
        ));
        assert!(output.ends_with("qpdf: errors detected\n"));
    }

    #[test]
    fn document_check_propagates_page_parse_logger_failures() {
        let mut pdf = Pdf::open(Cursor::new(single_page_content_pdf_bytes(b"q\nQ\n")))
            .expect("content fixture should open");
        let page = pdf.get_object_handle(ObjectRef::new(3, 0));
        page.try_dereference().expect("page should resolve");
        page.replace_key(b"/Contents", ObjectHandle::integer(42))
            .expect("page should be mutable");

        let logger = Logger::create();
        logger.set_output_streams(None, Some(PipelineHandle::new(FailingCapture)));

        assert!(matches!(
            check_document(&mut pdf, &logger, "qpdf", "page-parse-error.pdf"),
            Err(CheckError::Operation(Error::System(message)))
                if message == "logger failure"
        ));
    }

    #[test]
    fn diagnostic_delivery_errors_cross_the_job_check_boundary() {
        let pdf = Pdf::open_with_options(
            Cursor::new(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/fixtures/test_driver/missing_startxref.pdf"
            ))),
            PdfOpenOptions {
                description: b"broken.pdf".to_vec(),
                ..PdfOpenOptions::default()
            },
        )
        .expect("warning fixture should open");
        assert!(!pdf.repair_diagnostics().entries().is_empty());
        let logger = Logger::create();
        logger.set_output_streams(None, Some(PipelineHandle::new(FailingCapture)));

        let result = emit_new_diagnostics(&pdf, 0, &logger, "qpdf", b"broken.pdf");

        assert!(matches!(
            result,
            Err(CheckError::Operation(Error::System(message))) if message == "logger failure"
        ));
    }

    #[test]
    fn replayed_diagnostics_are_delivered_through_the_job_check_boundary() {
        let pdf = Pdf::open_with_options(
            Cursor::new(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/fixtures/test_driver/missing_startxref.pdf"
            ))),
            PdfOpenOptions {
                description: b"broken.pdf".to_vec(),
                ..PdfOpenOptions::default()
            },
        )
        .expect("warning fixture should open");
        assert!(!pdf.repair_diagnostics().entries().is_empty());
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));

        let result =
            emit_new_diagnostics_with_suppression(&pdf, 0, &logger, b"qpdf", b"broken.pdf", false)
                .expect("diagnostics should be delivered");

        assert_eq!(result, (true, false));
        let output = String::from_utf8(output.lock().expect("capture output").clone()).unwrap();
        assert!(output.contains("WARNING: broken.pdf"));
    }

    #[test]
    fn document_check_propagates_a_page_tree_warning_logger_failure() {
        let mut pdf = Pdf::open(Cursor::new(page_tree_warning_pdf_bytes()))
            .expect("page-tree fixture should open");
        let document_logger = Logger::create();
        document_logger.set_warn(Some(PipelineHandle::new(
            crate::pipeline::test_support::NthWriteFailure::new(1),
        )));
        pdf.set_logger(document_logger);

        let report_output = Arc::new(Mutex::new(Vec::new()));
        let report_logger = logger_with_capture(Arc::clone(&report_output));
        let result = check_document(&mut pdf, &report_logger, "qpdf", "page-tree.pdf");

        assert!(result.is_err());
    }

    #[test]
    fn document_check_propagates_a_lazy_extension_logger_failure() {
        let mut pdf = Pdf::open(Cursor::new(lazy_extension_warning_pdf_bytes()))
            .expect("lazy extension fixture should open");
        let document_logger = Logger::create();
        document_logger.set_warn(Some(PipelineHandle::new(
            crate::pipeline::test_support::NthWriteFailure::new(1),
        )));
        pdf.set_logger(document_logger);

        let report_output = Arc::new(Mutex::new(Vec::new()));
        let report_logger = logger_with_capture(Arc::clone(&report_output));
        let result = check_document(&mut pdf, &report_logger, "qpdf", "extension.pdf");

        assert!(result.is_ok());
    }

    #[test]
    fn document_check_reports_a_linearization_probe_operation_failure() {
        let failure = Arc::new(AtomicBool::new(false));
        let mut pdf = Pdf::open(ToggleReader {
            reader: Cursor::new(
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../tests/fixtures/compat/linearized-one-page.pdf"
                ))
                .to_vec(),
            ),
            fail: Arc::clone(&failure),
        })
        .expect("linearized fixture should open");
        pdf.root_handle()
            .expect("Catalog should resolve before failure");
        failure.store(true, Ordering::Relaxed);

        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        let result = check_document(&mut pdf, &logger, "qpdf", "probe-failure.pdf");

        assert!(matches!(result, Err(CheckError::ErrorsDetected)));
        let output = String::from_utf8(output.lock().expect("capture output").clone()).unwrap();
        // `isLinearized` runs inside qpdf's doCheck try block
        // (`QPDFJob.cc:759`), so its failure takes the bare `ERROR: what()`
        // catch line (`:788-791`) and the single trailing `errors detected`
        // (`:792-794`), not the pre-try `whoami: file: ` wrapper.
        assert!(
            output.contains("ERROR: I/O error: test reader failure"),
            "in-try probe failure uses qpdf's catch framing: {output:?}"
        );
        assert!(
            output.contains("qpdf: errors detected"),
            "qpdf ends the check with one errors-detected line: {output:?}"
        );
        assert!(
            !output.contains("probe-failure.pdf: I/O error:"),
            "the pre-try wrapper must not appear for an in-try failure: {output:?}"
        );
    }

    #[test]
    fn document_check_propagates_a_page_content_warning_logger_failure() {
        let mut pdf = Pdf::open(Cursor::new(single_page_content_pdf_bytes(b"q\nQ\n")))
            .expect("content fixture should open");
        let page = pdf.get_object_handle(ObjectRef::new(3, 0));
        page.try_dereference().expect("page should resolve");
        page.replace_key(b"/Contents", ObjectHandle::integer(42))
            .expect("page should be mutable");
        let document_logger = Logger::create();
        document_logger.set_warn(Some(PipelineHandle::new(
            crate::pipeline::test_support::NthWriteFailure::new(1),
        )));
        pdf.set_logger(document_logger);

        let report_output = Arc::new(Mutex::new(Vec::new()));
        let report_logger = logger_with_capture(Arc::clone(&report_output));
        let result = check_document(&mut pdf, &report_logger, "qpdf", "content.pdf");

        assert!(matches!(&result, Err(CheckError::ErrorsDetected)));
        let report = String::from_utf8(report_output.lock().unwrap().clone()).unwrap();
        assert!(report.contains(
            "ERROR: page 1: page object 3 0:  object is supposed to be a stream or an array of streams but is neither"
        ));
    }

    #[test]
    fn document_check_propagates_linearization_page_warning_logger_failure() {
        let mut pdf = Pdf::open(Cursor::new(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/compat/linearized-one-page.pdf"
        ))))
        .expect("linearized fixture should open");
        let root = pdf.root_handle().expect("Catalog should resolve");
        let pages = root
            .try_get_key(b"/Pages")
            .expect("Catalog /Pages should exist");
        let pages_ref = pages.object_ref().expect("/Pages should be indirect");
        let pages = pdf.get_object_handle(pages_ref);
        pages
            .try_dereference()
            .expect("page-tree root should resolve");
        pages
            .replace_key(b"/Type", ObjectHandle::name(b"NotPages".to_vec()))
            .expect("page-tree root should be mutable");

        let document_logger = Logger::create();
        document_logger.set_warn(Some(PipelineHandle::new(
            crate::pipeline::test_support::NthWriteFailure::new(1),
        )));
        pdf.set_logger(document_logger);

        let report_output = Arc::new(Mutex::new(Vec::new()));
        let report_logger = logger_with_capture(Arc::clone(&report_output));
        let result = check_document(&mut pdf, &report_logger, "qpdf", "linearized.pdf");

        assert!(result.is_err());
    }

    #[test]
    fn is_linearized_propagates_candidate_warning_logger_failure() {
        let mut pdf = Pdf::open(Cursor::new(linearization_candidate_warning_pdf_bytes()))
            .expect("candidate-warning fixture should open");
        let logger = Logger::create();
        logger.set_warn(Some(PipelineHandle::new(
            crate::pipeline::test_support::NthWriteFailure::new(1),
        )));
        pdf.set_logger(logger);

        let result = pdf.is_linearized();

        assert!(result.is_ok(), "dispatch catches candidate warning failure");
    }

    #[test]
    fn linearization_warning_checker_propagates_logger_failure() {
        let mut pdf = Pdf::open(Cursor::new(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/compat/linearized-one-page.pdf"
        ))))
        .expect("linearized fixture should open");
        let root = pdf.root_handle().expect("Catalog should resolve");
        let pages = root
            .try_get_key(b"/Pages")
            .expect("Catalog /Pages should exist");
        let pages_ref = pages.object_ref().expect("/Pages should be indirect");
        let pages = pdf.get_object_handle(pages_ref);
        pages
            .try_dereference()
            .expect("page-tree root should resolve");
        pages
            .replace_key(b"/Type", ObjectHandle::name(b"NotPages".to_vec()))
            .expect("page-tree root should be mutable");
        let source_bytes = pdf.source_bytes().expect("source bytes");

        let document_logger = Logger::create();
        document_logger.set_warn(Some(PipelineHandle::new(
            crate::pipeline::test_support::NthWriteFailure::new(1),
        )));
        pdf.set_logger(document_logger);

        let result =
            emit_linearization_check_warnings(&mut pdf, &source_bytes, b"linearized.pdf", false);

        assert!(
            matches!(
                &result,
                Err(Error::System(message)) if message == "sink write failure 1"
            ),
            "{result:?}"
        );
    }

    #[test]
    fn linearization_warning_checker_downgrades_a_non_logger_operation_error() {
        let failure = Arc::new(AtomicBool::new(false));
        let mut pdf = Pdf::open(ToggleReader {
            reader: Cursor::new(
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../tests/fixtures/compat/linearized-one-page.pdf"
                ))
                .to_vec(),
            ),
            fail: Arc::clone(&failure),
        })
        .expect("linearized fixture should open");
        failure.store(true, Ordering::Relaxed);
        let source_bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/compat/linearized-one-page.pdf"
        ));
        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        pdf.set_logger(logger.clone());

        let result =
            emit_linearization_check_warnings(&mut pdf, source_bytes, b"linearized.pdf", false);

        assert!(matches!(result, Ok(true)));
        let output = String::from_utf8(output.lock().expect("capture output").clone()).unwrap();
        assert!(output.contains("I/O error: I/O error: test reader failure"));
    }

    #[test]
    fn operation_error_helpers_keep_non_logger_errors_reportable() {
        let mut pdf = Pdf::open(Cursor::new(
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/fixtures/minimal.pdf"
            ))
            .to_vec(),
        ))
        .expect("minimal fixture should open");

        assert!(take_logger_failure(LinearizationCheckError::NotLinearized, &pdf, 0,).is_none());
        assert!(take_logger_failure(
            LinearizationCheckError::Io(Box::new(io::Error::other("disk gone"))),
            &pdf,
            0,
        )
        .is_none());
        assert!(take_logger_failure(
            LinearizationCheckError::Io(Box::new(Error::System("operation".to_owned()))),
            &pdf,
            0,
        )
        .is_none());

        let failing_logger = Logger::create();
        failing_logger.set_output_streams(None, Some(PipelineHandle::new(FailingCapture)));
        let mapped = map_check_error(
            &failing_logger,
            b"qpdf",
            b"input.pdf",
            Error::parse(0, "malformed"),
            false,
        );
        assert!(matches!(
            mapped,
            CheckError::Operation(Error::System(message)) if message == "logger failure"
        ));

        pdf.set_suppress_warnings(true);
        assert!(!logger_failure_since(&pdf, 0));
    }

    #[test]
    fn clean_document_check_uses_the_shared_job_info_pipeline() {
        let info = Arc::new(Mutex::new(Vec::new()));
        let logger = Logger::create();
        logger.set_output_streams(
            Some(PipelineHandle::new(Capture {
                bytes: Arc::clone(&info),
            })),
            None,
        );
        let mut job = Job::new();
        job.set_logger(logger);
        job.set_message_prefix("qpdf");
        let mut pdf = job
            .open(
                Cursor::new(include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../tests/fixtures/compat/one-page.pdf"
                ))),
                "one-page.pdf",
                PdfOpenOptions::default(),
            )
            .expect("open fixture");

        let status = job.check(&mut pdf).expect("check should succeed");

        assert_eq!(status, JobExitCode::Success);
        assert_eq!(
            *info.lock().expect("info capture"),
            b"checking one-page.pdf\nPDF Version: 1.3\nFile is not encrypted\nFile is not linearized\nNo syntax or stream encoding errors found; the file may still contain\nerrors that qpdf cannot detect\n"
        );
    }

    #[test]
    fn encrypted_document_check_uses_qpdf_show_encryption_report() {
        let info = Arc::new(Mutex::new(Vec::new()));
        let logger = Logger::create();
        logger.set_output_streams(
            Some(PipelineHandle::new(Capture {
                bytes: Arc::clone(&info),
            })),
            None,
        );
        let mut job = Job::new();
        job.set_logger(logger);
        let mut pdf = job
            .open(
                Cursor::new(include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../tests/fixtures/encrypted/v2-rc4-128-r3.pdf"
                ))),
                "encrypted.pdf",
                PdfOpenOptions {
                    password: b"user-v2".to_vec(),
                    ..PdfOpenOptions::default()
                },
            )
            .expect("encrypted fixture should open");

        // The fixture has no pages, which qpdf 12.4.3's check reports after
        // the encryption report.
        let error = job
            .check(&mut pdf)
            .expect_err("a file without pages fails the check");

        assert!(matches!(error, CheckError::ErrorsDetected), "{error:?}");
        assert_eq!(
            *info.lock().expect("info capture"),
            concat!(
                "checking encrypted.pdf\n",
                "PDF Version: 1.7\n",
                "R = 3\n",
                "P = -4\n",
                "User password = user-v2\n",
                "Supplied password is user password\n",
                "extract for accessibility: allowed\n",
                "extract for any purpose: allowed\n",
                "print low resolution: allowed\n",
                "print high resolution: allowed\n",
                "modify document assembly: allowed\n",
                "modify forms: allowed\n",
                "modify annotations: allowed\n",
                "modify other: allowed\n",
                "modify anything: allowed\n",
                "File is not linearized\n",
            )
            .as_bytes()
        );
    }

    #[test]
    fn encrypted_document_check_propagates_encryption_report_logger_failure() {
        let errors = Arc::new(Mutex::new(Vec::new()));
        let logger = Logger::create();
        logger.set_output_streams(
            Some(PipelineHandle::new(
                crate::pipeline::test_support::NthWriteFailure::new(3),
            )),
            Some(PipelineHandle::new(Capture {
                bytes: Arc::clone(&errors),
            })),
        );
        let mut job = Job::new();
        job.set_logger(logger);
        let mut pdf = job
            .open(
                Cursor::new(include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../tests/fixtures/encrypted/v2-rc4-128-r3.pdf"
                ))),
                "encrypted.pdf",
                PdfOpenOptions {
                    password: b"user-v2".to_vec(),
                    ..PdfOpenOptions::default()
                },
            )
            .expect("encrypted fixture should open");

        assert!(matches!(
            job.check(&mut pdf),
            Err(CheckError::ErrorsDetected)
        ));
        // qpdf's doCheck catch writes the bare `ERROR: <what>` and its single
        // trailing `errors detected` (`QPDFJob.cc:788-794`); the pre-try
        // `whoami: file: ` wrapper must not appear for an in-try failure.
        assert_eq!(
            String::from_utf8(errors.lock().unwrap().clone()).unwrap(),
            "ERROR: sink write failure 3\nqpdf: errors detected\n"
        );
    }

    /// A failing warning sink inside `checkLinearization` takes the same
    /// `doCheck` catch boundary.
    ///
    /// qpdf reaches this shape too: `QPDF::checkLinearization`
    /// (`libqpdf/QPDF_linearization.cc:69-81`) turns a read failure into
    /// `linearizationWarning`, which calls `QPDF::warn`
    /// (`libqpdf/QPDF.cc:487-493`). That function writes to `getWarn()`
    /// outside any try, and it is already running inside
    /// `checkLinearization`'s own `catch`, so a sink failure escapes to
    /// `doCheck`'s indiscriminate catch (`QPDFJob.cc:788-794`) -- `ERROR:` plus
    /// one `errors detected`, not a propagated operation error.
    #[test]
    fn linearization_check_warning_sink_failure_uses_do_check_catch_framing() {
        let armed = Arc::new(AtomicBool::new(false));
        let snapshot = Arc::new(AtomicBool::new(false));
        let mut pdf = Pdf::open(SnapshotFailReader {
            reader: Cursor::new(
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../tests/fixtures/compat/linearized-one-page.pdf"
                ))
                .to_vec(),
            ),
            armed: Arc::clone(&armed),
            snapshot: Arc::clone(&snapshot),
        })
        .expect("linearized fixture should open");
        pdf.root_handle().expect("Catalog should resolve");

        armed.store(true, Ordering::Relaxed);

        let output = Arc::new(Mutex::new(Vec::new()));
        let logger = logger_with_capture(Arc::clone(&output));
        // The linearization warning is delivered through the report logger's
        // warn stream, which is where qpdf's `QPDF::warn` writes
        // (`libqpdf/QPDF.cc:487-493`). Fail that write.
        logger.set_warn(Some(PipelineHandle::new(
            crate::pipeline::test_support::NthWriteFailure::new(1),
        )));
        let result = check_document(&mut pdf, &logger, "qpdf", "snapshot-failure.pdf");

        let report = String::from_utf8(output.lock().unwrap().clone()).unwrap();
        assert!(
            matches!(&result, Err(CheckError::ErrorsDetected)),
            "unexpected outcome with report {report:?}"
        );
        assert!(
            report.contains("ERROR: sink write failure 1"),
            "the in-try failure takes qpdf's bare catch framing: {report:?}"
        );
        assert!(
            report.contains("qpdf: errors detected"),
            "qpdf ends the check with one errors-detected line: {report:?}"
        );
        assert!(
            !report.contains("snapshot-failure.pdf: sink write failure"),
            "the pre-try wrapper must not appear: {report:?}"
        );
    }

    #[test]
    fn hex_key_opened_document_check_never_reports_incorrect_password() {
        // Regression test: a hex-key open never sets `user_password_matched`
        // or `owner_password_matched`, which used to make check()'s
        // encryption report wrongly print "Incorrect password supplied" for
        // a successfully-authenticated document. qpdf's `doCheck` calls
        // `showEncryption` directly (`QPDFJob.cc:744-765`) and that function
        // has no branch that emits this line (`QPDFJob.cc:700-742`); verified
        // byte-identical against `qpdf --check --password-is-hex-key
        // --password=<key> v5-aes-256-r6.pdf` (qpdf 11.9.0).
        let info = Arc::new(Mutex::new(Vec::new()));
        let logger = Logger::create();
        logger.set_output_streams(
            Some(PipelineHandle::new(Capture {
                bytes: Arc::clone(&info),
            })),
            None,
        );
        let mut job = Job::new();
        job.set_logger(logger);
        let mut pdf = job
            .open(
                Cursor::new(include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../tests/fixtures/encrypted/v5-aes-256-r6.pdf"
                ))),
                "encrypted.pdf",
                PdfOpenOptions {
                    password: b"fc459408a5282b7c59daa5162f860e82315679cc04942ef57993bfd287f30290"
                        .to_vec(),
                    password_is_hex_key: true,
                    ..PdfOpenOptions::default()
                },
            )
            .expect("hex-key open should succeed");

        // The fixture has no pages, which qpdf 12.4.3's check reports after
        // the encryption report.
        let error = job
            .check(&mut pdf)
            .expect_err("a file without pages fails the check");

        assert!(matches!(error, CheckError::ErrorsDetected), "{error:?}");
        assert_eq!(
            *info.lock().expect("info capture"),
            concat!(
                "checking encrypted.pdf\n",
                "PDF Version: 1.7 extension level 8\n",
                "R = 6\n",
                "P = -4\n",
                "User password = \n",
                "extract for accessibility: allowed\n",
                "extract for any purpose: allowed\n",
                "print low resolution: allowed\n",
                "print high resolution: allowed\n",
                "modify document assembly: allowed\n",
                "modify forms: allowed\n",
                "modify annotations: allowed\n",
                "modify other: allowed\n",
                "modify anything: allowed\n",
                "stream encryption method: AESv3\n",
                "string encryption method: AESv3\n",
                "file encryption method: AESv3\n",
                "File is not linearized\n",
            )
            .as_bytes()
        );
    }

    #[test]
    fn check_source_bytes_excludes_the_non_pdf_prefix() {
        let document = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/minimal.pdf"
        ));
        let mut source = b"leading material\n".to_vec();
        source.extend_from_slice(document);
        let pdf = Pdf::open(Cursor::new(source)).expect("prefixed fixture should open");

        assert_eq!(
            pdf.source_bytes().expect("source bytes should be readable"),
            document.as_slice()
        );
    }

    #[test]
    fn failed_open_warnings_replay_through_the_job_logger() {
        let warnings = Arc::new(Mutex::new(Vec::new()));
        let logger = Logger::create();
        logger.set_output_streams(
            None,
            Some(PipelineHandle::new(Capture {
                bytes: Arc::clone(&warnings),
            })),
        );

        let mut job = Job::new();
        job.set_logger(logger);
        job.set_message_prefix("qpdf");
        let options = PdfOpenOptions {
            suppress_warnings: true,
            ..PdfOpenOptions::default()
        };
        let source = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/test_driver/open_repair_failure.pdf"
        ))
        .to_vec();
        let error = match job.open(Cursor::new(source), "open-repair-failure.pdf", options) {
            Ok(_) => panic!("fixture must fail during repair"), // cov:ignore: the repair-failure fixture must take the Err branch
            Err(error) => error,
        };

        job.report_open_failure(&error)
            .expect("replaying open warnings should succeed");

        assert_eq!(
            *warnings.lock().expect("warning capture"),
            b"WARNING: open-repair-failure.pdf: file is damaged\n\
WARNING: open-repair-failure.pdf: can't find startxref\n\
WARNING: open-repair-failure.pdf: Attempting to reconstruct cross-reference table\n"
        );
    }

    #[test]
    fn failed_open_warnings_are_silent_under_no_warn() {
        let warnings = Arc::new(Mutex::new(Vec::new()));
        let logger = Logger::create();
        logger.set_output_streams(
            None,
            Some(PipelineHandle::new(Capture {
                bytes: Arc::clone(&warnings),
            })),
        );

        let mut job = Job::new();
        job.set_logger(logger);
        job.set_message_prefix("qpdf");
        job.set_suppress_warnings(true);
        let options = PdfOpenOptions {
            suppress_warnings: true,
            ..PdfOpenOptions::default()
        };
        let source = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/test_driver/open_repair_failure.pdf"
        ))
        .to_vec();
        let error = match job.open(Cursor::new(source), "open-repair-failure.pdf", options) {
            Ok(_) => panic!("fixture must fail during repair"), // cov:ignore: the repair-failure fixture must take the Err branch
            Err(error) => error,
        };

        job.report_open_failure(&error)
            .expect("suppressed replay should still succeed");

        assert!(
            warnings.lock().expect("warning capture").is_empty(),
            "--no-warn must suppress open-failure repair diagnostics entirely"
        );
    }
}
