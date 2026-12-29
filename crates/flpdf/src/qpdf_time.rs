//! Represent, format, and parse PDF date and time values.
//!
//! qpdf correspondence: `QUtil::QPDFTime`, `get_current_qpdf_time`, `qpdf_time_to_pdf_time`, `qpdf_time_to_iso8601`, `pdf_time_to_qpdf_time`, and `pdf_time_to_iso8601`.
//!
//! Source details: `include/qpdf/QUtil.hh:227-275`, `libqpdf/QUtil.cc:868-995`.
//! The public items are re-exported from [`crate::qutil`], which is the
//! module that mirrors qpdf's `QUtil` namespace.

use std::sync::OnceLock;

use crate::qutil::int_to_string;

/// A point in time with second granularity and a time zone offset.
///
/// This is qpdf's portable `QUtil::QPDFTime` structure. `year` is the actual
/// year, `month` is `1..=12`, `day` is `1..=31`, and `tz_delta` is the number
/// of minutes *before* UTC (so a zone east of UTC has a negative value).
/// Values are not range-checked, matching qpdf.
#[doc(alias = "QPDFTime")]
#[doc(alias = "QUtil::QPDFTime")]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Time {
    /// The actual year, with no 1900 offset.
    pub year: i32,
    /// The month, `1..=12`.
    pub month: i32,
    /// The day of the month, `1..=31`.
    pub day: i32,
    /// The hour.
    pub hour: i32,
    /// The minute.
    pub minute: i32,
    /// The second.
    pub second: i32,
    /// Minutes before UTC.
    pub tz_delta: i32,
}

impl Time {
    /// Construct a time from its components.
    pub const fn new(
        year: i32,
        month: i32,
        day: i32,
        hour: i32,
        minute: i32,
        second: i32,
        tz_delta: i32,
    ) -> Self {
        Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
            tz_delta,
        }
    }
}

/// Return the current time as seconds since the Unix epoch.
///
/// When the `SOURCE_DATE_EPOCH` environment variable is set to a non-empty
/// value, that value is returned instead, so output that embeds the time can
/// be reproduced. This is qpdf's `QUtil::get_current_time`.
///
/// # Errors
///
/// Returns [`crate::Error::System`] when `SOURCE_DATE_EPOCH` is set to
/// anything other than a non-negative decimal integer that fits in an `i64`.
#[doc(alias = "QUtil::get_current_time")]
pub fn get_current_time() -> crate::Result<i64> {
    if let Some(seconds) = source_date_epoch()? {
        return Ok(seconds);
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    Ok(i64::try_from(now).unwrap_or(i64::MAX))
}

/// Return the current local time with its time zone offset.
///
/// When the `SOURCE_DATE_EPOCH` environment variable is set to a non-empty
/// value, that time is returned in UTC instead, whatever the local time
/// zone. This is qpdf's `QUtil::get_current_qpdf_time`.
///
/// # Errors
///
/// Returns [`crate::Error::System`] when `SOURCE_DATE_EPOCH` is set to
/// anything other than a non-negative decimal integer that fits in an `i64`.
#[doc(alias = "QUtil::get_current_qpdf_time")]
pub fn get_current_qpdf_time() -> crate::Result<Time> {
    if let Some(seconds) = source_date_epoch()? {
        return Ok(utc_time_from_epoch(seconds));
    }
    Ok(current_qpdf_time())
}

/// The value of the `SOURCE_DATE_EPOCH` environment variable, if set and not
/// empty (qpdf's `util::source_date_epoch`, `libqpdf/QUtil.cc:870-887`).
pub(crate) fn source_date_epoch() -> crate::Result<Option<i64>> {
    parse_source_date_epoch(std::env::var_os("SOURCE_DATE_EPOCH"))
}

/// Parse a `SOURCE_DATE_EPOCH` value. qpdf treats an empty value as unset and
/// accepts only ASCII digits that `std::from_chars` converts to `time_t`
/// without overflow.
fn parse_source_date_epoch(value: Option<std::ffi::OsString>) -> crate::Result<Option<i64>> {
    let Some(value) = value else {
        return Ok(None);
    };
    let bytes = value.as_encoded_bytes();
    if bytes.is_empty() {
        return Ok(None);
    }
    if bytes.iter().all(u8::is_ascii_digit) {
        let parsed = std::str::from_utf8(bytes)
            .ok()
            .and_then(|digits| digits.parse::<i64>().ok());
        if let Some(seconds) = parsed {
            return Ok(Some(seconds));
        }
    }
    Err(crate::Error::System(format!(
        "invalid value for SOURCE_DATE_EPOCH: {}",
        String::from_utf8_lossy(bytes)
    )))
}

/// Convert seconds since the Unix epoch to a UTC [`Time`], as qpdf's
/// `get_current_qpdf_time` does with `std::chrono::year_month_day` and
/// `hh_mm_ss` (`libqpdf/QUtil.cc:892-905`).
fn utc_time_from_epoch(seconds: i64) -> Time {
    let days = seconds.div_euclid(86_400);
    let seconds_today = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    Time::new(
        year as i32,
        month as i32,
        day as i32,
        (seconds_today / 3_600) as i32,
        ((seconds_today / 60) % 60) as i32,
        (seconds_today % 60) as i32,
        0,
    )
}

/// Format `qtm`'s time zone suffix: `Z` for UTC, otherwise a sign followed by
/// hours and minutes joined by `separator` and terminated by `terminator`.
///
/// The sign is inverted relative to `tz_delta` because qpdf stores minutes
/// *before* UTC (`libqpdf/QUtil.cc:918-929,940-951`).
fn tz_offset(qtm: &Time, separator: &str, terminator: &str) -> String {
    let mut t = i64::from(qtm.tz_delta);
    if t == 0 {
        return "Z".to_owned();
    }
    let mut result = String::new();
    if t < 0 {
        t = -t;
        result.push('+');
    } else {
        result.push('-');
    }
    result.push_str(&int_to_string(t / 60, 2));
    result.push_str(separator);
    result.push_str(&int_to_string(t % 60, 2));
    result.push_str(terminator);
    result
}

/// Convert a [`Time`] to a PDF timestamp string.
///
/// The result has the form `D:yyyymmddhhmmss<z>`, where `<z>` is `Z` for
/// UTC or `+hh'mm'` / `-hh'mm'` for a time zone offset, for example
/// `D:20210207161528-05'00'`. This is qpdf's `QUtil::qpdf_time_to_pdf_time`.
///
/// # Examples
///
/// ```
/// use flpdf::qutil::{qpdf_time_to_pdf_time, Time};
///
/// let time = Time::new(2021, 2, 7, 16, 15, 28, 300);
/// assert_eq!(qpdf_time_to_pdf_time(&time), "D:20210207161528-05'00'");
/// ```
pub fn qpdf_time_to_pdf_time(qtm: &Time) -> String {
    let mut result = String::with_capacity(23);
    result.push_str("D:");
    result.push_str(&int_to_string(i64::from(qtm.year), 4));
    for value in [qtm.month, qtm.day, qtm.hour, qtm.minute, qtm.second] {
        result.push_str(&int_to_string(i64::from(value), 2));
    }
    result.push_str(&tz_offset(qtm, "'", "'"));
    result
}

/// Convert a [`Time`] to a second-granularity ISO 8601 timestamp.
///
/// The result has the form `yyyy-mm-ddThh:mm:ss<z>`, where `<z>` is `Z` for
/// UTC or `+hh:mm` / `-hh:mm`. This is qpdf's `QUtil::qpdf_time_to_iso8601`.
pub fn qpdf_time_to_iso8601(qtm: &Time) -> String {
    let mut result = String::with_capacity(25);
    result.push_str(&int_to_string(i64::from(qtm.year), 4));
    result.push('-');
    result.push_str(&int_to_string(i64::from(qtm.month), 2));
    result.push('-');
    result.push_str(&int_to_string(i64::from(qtm.day), 2));
    result.push('T');
    result.push_str(&int_to_string(i64::from(qtm.hour), 2));
    result.push(':');
    result.push_str(&int_to_string(i64::from(qtm.minute), 2));
    result.push(':');
    result.push_str(&int_to_string(i64::from(qtm.second), 2));
    result.push_str(&tz_offset(qtm, ":", ""));
    result
}

/// Parse a PDF timestamp string into a [`Time`].
///
/// Only the complete form is accepted: `D:` followed by exactly fourteen
/// digits (`yyyymmddhhmmss`) and then nothing, `Z`, or `+hh'mm'` /
/// `-hh'mm'`. Field values are not range-checked. Returns `None` when the
/// string does not have that shape. This is qpdf's
/// `QUtil::pdf_time_to_qpdf_time`; pass the result to
/// [`Option::is_some`] to only check validity.
///
/// # Examples
///
/// ```
/// use flpdf::qutil::{pdf_time_to_qpdf_time, Time};
///
/// assert_eq!(
///     pdf_time_to_qpdf_time(b"D:20210207161528-05'00'"),
///     Some(Time::new(2021, 2, 7, 16, 15, 28, 300))
/// );
/// assert_eq!(pdf_time_to_qpdf_time(b"D:2021"), None);
/// ```
pub fn pdf_time_to_qpdf_time(pdf_time: &[u8]) -> Option<Time> {
    // qpdf matches `^D:([0-9]{4})([0-9]{2})([0-9]{2})([0-9]{2})([0-9]{2})
    // ([0-9]{2})(?:(Z?)|([\+\-])([0-9]{2})'([0-9]{2})')$`
    // (`libqpdf/QUtil.cc:962-964`). The fixed-width shape is checked byte by
    // byte here; the three alternatives have total lengths 16, 17, and 23.
    let digits = |range: std::ops::Range<usize>| -> Option<i32> {
        let field = pdf_time.get(range)?;
        if !field.iter().all(u8::is_ascii_digit) {
            return None;
        }
        Some(
            field
                .iter()
                .fold(0, |value, digit| value * 10 + i32::from(digit - b'0')),
        )
    };
    if !pdf_time.starts_with(b"D:") {
        return None;
    }
    let year = digits(2..6)?;
    let month = digits(6..8)?;
    let day = digits(8..10)?;
    let hour = digits(10..12)?;
    let minute = digits(12..14)?;
    let second = digits(14..16)?;
    let tz_delta = match &pdf_time[16..] {
        b"" | b"Z" => 0,
        [sign @ (b'+' | b'-'), _, _, b'\'', _, _, b'\''] => {
            let delta = digits(17..19)? * 60 + digits(20..22)?;
            if *sign == b'+' {
                -delta
            } else {
                delta
            }
        }
        _ => return None,
    };
    Some(Time::new(year, month, day, hour, minute, second, tz_delta))
}

/// Convert a PDF timestamp string to a second-granularity ISO 8601 timestamp.
///
/// Returns `None` when [`pdf_time_to_qpdf_time`] rejects the input. This is
/// qpdf's `QUtil::pdf_time_to_iso8601`.
///
/// # Examples
///
/// ```
/// use flpdf::qutil::pdf_time_to_iso8601;
///
/// assert_eq!(
///     pdf_time_to_iso8601(b"D:20210207161528+09'30'").as_deref(),
///     Some("2021-02-07T16:15:28+09:30")
/// );
/// ```
pub fn pdf_time_to_iso8601(pdf_time: &[u8]) -> Option<String> {
    pdf_time_to_qpdf_time(pdf_time).map(|qtm| qpdf_time_to_iso8601(&qtm))
}

/// Return qpdf's process-stable default attachment date.
///
/// qpdf computes this once per process (`static std::string now` in
/// `libqpdf/QPDFJob_config.cc:914`).
pub(crate) fn default_pdf_date() -> crate::Result<&'static [u8]> {
    static DEFAULT_DATE: OnceLock<String> = OnceLock::new();
    if let Some(date) = DEFAULT_DATE.get() {
        return Ok(date.as_bytes());
    }
    // A function-local static whose initializer throws is initialized again
    // on the next call, so an invalid `SOURCE_DATE_EPOCH` is not cached.
    let date = qpdf_time_to_pdf_time(&get_current_qpdf_time()?);
    Ok(DEFAULT_DATE.get_or_init(|| date).as_bytes())
}

#[cfg(unix)]
#[allow(unsafe_code)]
mod unix_platform {
    use super::Time;

    unsafe extern "C" {
        fn tzset();
    }

    pub(super) fn current_qpdf_time() -> Time {
        let now = {
            // SAFETY: `time` accepts a null output pointer when only the return
            // value is requested, as in qpdf's `time(nullptr)` call.
            unsafe { libc::time(std::ptr::null_mut()) }
        };
        {
            // SAFETY: `tzset` refreshes the C library's process timezone state;
            // it takes no arguments and has no Rust-visible aliasing contract.
            unsafe { tzset() };
        }

        let mut local = std::mem::MaybeUninit::<libc::tm>::uninit();
        let local_ptr = {
            // SAFETY: `local` points to writable storage for one `libc::tm`, and
            // `now` is a valid value returned by `time`.
            unsafe { libc::localtime_r(&now, local.as_mut_ptr()) }
        };
        assert!(!local_ptr.is_null(), "localtime_r failed");
        let local = {
            // SAFETY: a non-null `localtime_r` result means the supplied storage
            // was initialized with the converted calendar value.
            unsafe { local.assume_init() }
        };

        Time::new(
            local.tm_year + 1900,
            local.tm_mon + 1,
            local.tm_mday,
            local.tm_hour,
            local.tm_min,
            local.tm_sec,
            // qpdf stores minutes before UTC, while `tm_gmtoff` is seconds after
            // UTC (`libqpdf/QUtil.cc:892-894`).
            -(local.tm_gmtoff / 60) as i32,
        )
    }
}

#[cfg(unix)]
fn current_qpdf_time() -> Time {
    unix_platform::current_qpdf_time()
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows_platform {
    use super::Time;
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};

    pub(super) fn current_qpdf_time() -> Time {
        let mut local = SYSTEMTIME::default();
        let mut timezone = TIME_ZONE_INFORMATION::default();
        // SAFETY: both Windows APIs receive pointers to initialized writable
        // structures of the exact types declared by the Windows SDK. qpdf uses
        // the same APIs and takes `TIME_ZONE_INFORMATION::Bias` directly.
        unsafe {
            GetLocalTime(&mut local);
            let _ = GetTimeZoneInformation(&mut timezone);
        }

        Time::new(
            i32::from(local.wYear),
            i32::from(local.wMonth),
            i32::from(local.wDay),
            i32::from(local.wHour),
            i32::from(local.wMinute),
            i32::from(local.wSecond),
            timezone.Bias,
        )
    }
}

#[cfg(windows)]
fn current_qpdf_time() -> Time {
    windows_platform::current_qpdf_time()
}

#[cfg(not(any(unix, windows)))]
fn current_qpdf_time() -> Time {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    utc_time_from_epoch(i64::try_from(now).unwrap_or(i64::MAX))
}

fn civil_from_days(days_since_epoch: i64) -> (i64, i64, i64) {
    // Howard Hinnant's proleptic Gregorian conversion, with the Unix epoch
    // at 1970-01-01, as `std::chrono::year_month_day` computes it.
    let shifted = days_since_epoch.saturating_add(719_468);
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_part = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_part + 2) / 5 + 1;
    let month = month_part + if month_part < 10 { 3 } else { -9 };
    let year = year + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_zero_offset_as_utc() {
        let time = Time::new(2026, 8, 20, 22, 47, 33, 0);
        assert_eq!(qpdf_time_to_pdf_time(&time), "D:20260820224733Z");
        assert_eq!(qpdf_time_to_iso8601(&time), "2026-08-20T22:47:33Z");
    }

    #[test]
    fn formats_negative_qpdf_offset_as_positive_pdf_offset() {
        let time = Time::new(2026, 8, 20, 22, 47, 33, -540);
        assert_eq!(qpdf_time_to_pdf_time(&time), "D:20260820224733+09'00'");
        assert_eq!(qpdf_time_to_iso8601(&time), "2026-08-20T22:47:33+09:00");
    }

    #[test]
    fn formats_positive_qpdf_offset_as_negative_pdf_offset() {
        let time = Time::new(2026, 8, 20, 22, 47, 33, 90);
        assert_eq!(qpdf_time_to_pdf_time(&time), "D:20260820224733-01'30'");
        assert_eq!(qpdf_time_to_iso8601(&time), "2026-08-20T22:47:33-01:30");
    }

    #[test]
    fn formats_out_of_range_fields_with_qpdf_padding() {
        // qpdf's `int_to_string(n, length)` pads zeros in front of the sign.
        let time = Time::new(-5, 13, 0, 24, 60, 61, -1);
        assert_eq!(qpdf_time_to_pdf_time(&time), "D:00-51300246061+00'01'");
    }

    #[test]
    fn parses_source_date_epoch_like_qpdf() {
        use std::ffi::OsString;
        assert_eq!(parse_source_date_epoch(None).unwrap(), None);
        assert_eq!(
            parse_source_date_epoch(Some(OsString::new())).unwrap(),
            None
        );
        assert_eq!(
            parse_source_date_epoch(Some(OsString::from("1612969439"))).unwrap(),
            Some(1_612_969_439)
        );
        assert_eq!(
            parse_source_date_epoch(Some(OsString::from("0"))).unwrap(),
            Some(0)
        );
        for bad in ["potato", "-1", "+1", " 1", "12a", "99999999999999999999"] {
            let err = parse_source_date_epoch(Some(OsString::from(bad))).unwrap_err();
            assert_eq!(
                err.to_string(),
                format!("invalid value for SOURCE_DATE_EPOCH: {bad}")
            );
            assert!(matches!(err, crate::Error::System(_)));
        }
    }

    #[test]
    fn converts_epoch_seconds_to_utc_time() {
        let time = utc_time_from_epoch(1_612_969_439);
        assert_eq!(qpdf_time_to_pdf_time(&time), "D:20210210150359Z");
        assert_eq!(
            qpdf_time_to_pdf_time(&utc_time_from_epoch(0)),
            "D:19700101000000Z"
        );
        // Leap day and the last second of a day.
        assert_eq!(
            qpdf_time_to_pdf_time(&utc_time_from_epoch(951_868_799)),
            "D:20000229235959Z"
        );
    }

    #[test]
    fn caches_the_default_date() {
        assert_eq!(default_pdf_date().unwrap(), default_pdf_date().unwrap());
        assert!(pdf_time_to_qpdf_time(default_pdf_date().unwrap()).is_some());
        let now = current_qpdf_time();
        assert!(now.year >= 2000);
    }

    #[test]
    fn parses_all_three_suffix_forms() {
        assert_eq!(
            pdf_time_to_qpdf_time(b"D:20210207161528"),
            Some(Time::new(2021, 2, 7, 16, 15, 28, 0))
        );
        assert_eq!(
            pdf_time_to_qpdf_time(b"D:20210207161528Z"),
            Some(Time::new(2021, 2, 7, 16, 15, 28, 0))
        );
        assert_eq!(
            pdf_time_to_qpdf_time(b"D:20210207161528+05'30'"),
            Some(Time::new(2021, 2, 7, 16, 15, 28, -330))
        );
        assert_eq!(
            pdf_time_to_qpdf_time(b"D:20210207161528-05'30'"),
            Some(Time::new(2021, 2, 7, 16, 15, 28, 330))
        );
        // No range checks, like qpdf.
        assert_eq!(
            pdf_time_to_qpdf_time(b"D:99991399996199+99'99'"),
            Some(Time::new(9999, 13, 99, 99, 61, 99, -(99 * 60 + 99)))
        );
    }

    #[test]
    fn rejects_everything_else() {
        for input in [
            &b""[..],
            b"20210207161528",
            b"D:2021",
            b"D:202102071615",
            b"D:2021020716152",
            b"D:2021020716152x",
            b"D:20210207161528z",
            b"D:20210207161528ZZ",
            b"D:20210207161528+05",
            b"D:20210207161528+05'30",
            b"D:20210207161528+05'3x'",
            b"D:20210207161528+x5'30'",
            b"D:20210207161528*05'30'",
            b"D:20210207161528+05:30'",
            b"D:20210207161528+05'30'x",
            b"d:20210207161528",
        ] {
            assert_eq!(pdf_time_to_qpdf_time(input), None, "{input:?}");
            assert_eq!(pdf_time_to_iso8601(input), None, "{input:?}");
        }
    }

    #[test]
    fn converts_pdf_time_to_iso8601() {
        assert_eq!(
            pdf_time_to_iso8601(b"D:20210207161528-00'00'").as_deref(),
            Some("2021-02-07T16:15:28Z")
        );
        assert_eq!(
            pdf_time_to_iso8601(b"D:20210207161528").as_deref(),
            Some("2021-02-07T16:15:28Z")
        );
    }
}
