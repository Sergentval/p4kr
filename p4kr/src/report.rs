//! Summaries of extraction and DataForge commands: the lines to print and the exit code.

use crate::lang::{self, ExtractCounts, Lang};
use p4kr_core::Archive;
use p4kr_core::dcb::DcbReport;
use p4kr_core::extract::Report;

/// Summary of a command, ready to be shown.
pub struct Summary {
    /// Summary line (standard output).
    pub line: String,
    /// One line per error, refusal or failure (standard error), in the current order.
    pub problems: Vec<String>,
    /// One line per warning (standard error), without effect on `code`.
    pub notices: Vec<String>,
    /// Exit code: 1 if at least one entry, XML conversion or record failed, otherwise 0.
    pub code: u8,
}

/// Failure and I/O error lines of a `.dcb`, prefixed by `name`.
fn failed_lines(lang: Lang, name: &str, d: &DcbReport) -> Vec<String> {
    let failed = d
        .failed
        .iter()
        .map(|(digest, e)| lang::record_failed(lang, name, digest, e));
    let io = d
        .io_errors
        .iter()
        .map(|(digest, kind)| lang::record_io_error(lang, name, digest, kind));
    failed.chain(io).collect()
}

/// Notices of a `.dcb`: records over the output cap (warnings), then the weak pointers named by
/// their owner with `--stable-pointers`, prefixed by `source` (the `.dcb` entry) when there is one.
fn notice_lines(lang: Lang, name: &str, source: Option<&str>, d: &DcbReport) -> Vec<String> {
    let oversized = d
        .oversized
        .iter()
        .map(|path| lang::record_oversized(lang, name, path));
    let pointers = d
        .pointers
        .map(|p| lang::stable_pointers(lang, source, p.resolved, p.total));
    oversized.chain(pointers).collect()
}

/// Summary of an extraction or a verification. An entry moved aside in favour of a record
/// (`DcbReport::displaced`, e.g. `tagdatabase.tagdatabase.xml` on every game build) is expected and
/// stays silent: the record takes the path, the entry is kept as `<name>.p4k-entry.<extension>`.
pub fn extract_summary(a: &Archive, r: &Report, xml: bool, lang: Lang) -> Summary {
    let sep = lang::prompt_separator(lang);
    let mut problems = Vec::new();
    let mut notices = Vec::new();
    for (i, e) in &r.errors {
        problems.push(format!(
            "{}{sep}{}{sep}{e}",
            a.name(*i).unwrap_or("?"),
            e.kind()
        ));
    }
    for i in &r.xml_failed {
        problems.push(lang::xml_conversion_failed(lang, a.name(*i).unwrap_or("?")));
    }
    let mut records = 0;
    let mut dcb_failed = false;
    for (i, res) in &r.dcb {
        let name = a.name(*i).unwrap_or("?");
        match res {
            Ok(d) => {
                records += d.records;
                dcb_failed |= !d.failed.is_empty();
                problems.extend(failed_lines(lang, name, d));
                notices.extend(notice_lines(lang, name, Some(name), d));
            }
            Err(e) => {
                dcb_failed = true;
                problems.push(lang::dataforge_refused(lang, name, e));
            }
        }
    }
    let line = lang::extract_line(
        lang,
        &ExtractCounts {
            entries: r.entries,
            bytes: r.bytes,
            errors: r.errors.len(),
            threads: r.threads,
            xml: xml.then_some((r.converted, r.xml_failed.len(), records)),
        },
    );
    let code = u8::from(!r.errors.is_empty() || !r.xml_failed.is_empty() || dcb_failed);
    Summary {
        line,
        problems,
        notices,
        code,
    }
}

/// Summary of `p4kr dcb`.
pub fn dcb_summary(d: &DcbReport, lang: Lang) -> Summary {
    Summary {
        line: lang::dcb_line(lang, d.records, d.failed.len(), d.bytes),
        problems: failed_lines(lang, lang::record_word(lang), d),
        notices: notice_lines(lang, lang::record_word(lang), None, d),
        code: u8::from(!d.failed.is_empty()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p4kr_dataforge::RecordError;

    fn failing_dcb() -> DcbReport {
        DcbReport {
            records: 2,
            failed: vec![("ab12".to_string(), RecordError::Collision)],
            bytes: 10,
            io_errors: Vec::new(),
            ..DcbReport::default()
        }
    }

    fn oversized_dcb() -> DcbReport {
        DcbReport {
            records: 1,
            oversized: vec!["libs/big.xml".to_string()],
            ..DcbReport::default()
        }
    }

    #[test]
    fn an_oversized_record_is_a_warning_and_not_a_failure() {
        let s = dcb_summary(&oversized_dcb(), Lang::En);
        assert!(s.problems.is_empty());
        assert_eq!(s.code, 0);
        assert_eq!(
            s.notices,
            [
                "warning: record: record libs/big.xml: not written, XML beyond 256 MiB (leave it out with --skip-record)"
            ]
        );
        let mut r = empty_report();
        r.dcb.push((0, Ok(oversized_dcb())));
        let s = extract_summary(&archive(), &r, true, Lang::Fr);
        assert!(s.problems.is_empty());
        assert_eq!(s.code, 0);
        assert_eq!(
            s.notices,
            [lang::record_oversized(
                Lang::Fr,
                archive().name(0).unwrap_or("?"),
                "libs/big.xml"
            )]
        );
    }

    #[test]
    fn dcb_with_failure() {
        let s = dcb_summary(&failing_dcb(), Lang::Fr);
        assert_eq!(s.line, lang::dcb_line(Lang::Fr, 2, 1, 10));
        assert_eq!(s.problems.len(), 1);
        let prefix = format!(
            "{0}{1}{0} ab12{1}",
            lang::record_word(Lang::Fr),
            lang::prompt_separator(Lang::Fr)
        );
        assert!(s.problems[0].starts_with(&prefix), "{:?}", s.problems);
        assert_eq!(s.code, 1);
    }

    #[test]
    fn dcb_with_failure_in_english() {
        let s = dcb_summary(&failing_dcb(), Lang::En);
        assert_eq!(s.line, "2 records written, 1 failed, 10 bytes");
        assert_eq!(
            s.problems,
            ["record: record ab12: path already taken by another output"]
        );
        assert_eq!(s.code, 1);
    }

    #[test]
    fn dcb_without_failure() {
        let d = DcbReport {
            records: 2,
            bytes: 10,
            ..DcbReport::default()
        };
        for lang in [Lang::En, Lang::Fr] {
            let s = dcb_summary(&d, lang);
            assert!(s.problems.is_empty());
            assert_eq!(s.code, 0);
        }
    }

    #[test]
    fn io_errors_name_the_kind() {
        let d = DcbReport {
            io_errors: vec![("ab12".to_string(), std::io::ErrorKind::NotFound)],
            ..DcbReport::default()
        };
        let en = dcb_summary(&d, Lang::En).problems;
        assert_eq!(en, ["record: record ab12: I/O error (entity not found)"]);
        let fr = dcb_summary(&d, Lang::Fr).problems;
        assert_eq!(
            fr,
            [lang::record_io_error(
                Lang::Fr,
                lang::record_word(Lang::Fr),
                "ab12",
                &std::io::ErrorKind::NotFound
            )]
        );
    }

    fn displaced_report() -> Report {
        let mut r = empty_report();
        r.dcb.push((
            0,
            Ok(DcbReport {
                records: 1,
                displaced: vec![("o/a.xml".into(), "o/a.p4k-entry.xml".into())],
                ..DcbReport::default()
            }),
        ));
        r
    }

    #[test]
    fn a_displaced_entry_is_silent_and_not_a_failure() {
        let a = archive();
        for lang in [Lang::Fr, Lang::En] {
            let s = extract_summary(&a, &displaced_report(), true, lang);
            assert!(s.problems.is_empty());
            assert_eq!(s.code, 0);
        }
    }

    fn empty_report() -> Report {
        Report {
            entries: 0,
            bytes: 0,
            threads: 1,
            errors: Vec::new(),
            converted: 0,
            xml_failed: Vec::new(),
            dcb: Vec::new(),
        }
    }

    fn archive() -> Archive {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../testdata/synth.p4k");
        Archive::open(&path).unwrap()
    }

    #[test]
    fn extract_empty_report() {
        let a = archive();
        let s = extract_summary(&a, &empty_report(), true, Lang::Fr);
        let counts = ExtractCounts {
            entries: 0,
            bytes: 0,
            errors: 0,
            threads: 1,
            xml: Some((0, 0, 0)),
        };
        assert_eq!(s.line, lang::extract_line(Lang::Fr, &counts));
        assert!(s.problems.is_empty());
        assert_eq!(s.code, 0);
    }

    #[test]
    fn extract_empty_report_in_english() {
        let a = archive();
        let s = extract_summary(&a, &empty_report(), false, Lang::En);
        assert_eq!(s.line, "0 entries, 0 bytes, 0 errors, 1 thread");
        assert!(s.problems.is_empty());
        assert_eq!(s.code, 0);
        let s = extract_summary(&a, &empty_report(), true, Lang::En);
        assert_eq!(
            s.line,
            "0 entries, 0 bytes, 0 errors, 1 thread, 0 converted to XML, 0 failed conversions, 0 DataForge records"
        );
    }

    #[test]
    fn the_error_kind_appears_once_in_the_report_line() {
        let a = archive();
        let mut r = empty_report();
        r.errors
            .push((0, p4kr_core::P4kError::DecompressError("bad frame".into())));
        let s = extract_summary(&a, &r, false, Lang::En);
        assert_eq!(s.problems.len(), 1);
        assert_eq!(s.problems[0].matches("zstd").count(), 1, "{:?}", s.problems);
        assert!(s.problems[0].contains("zstd: decompression: bad frame"));
    }

    #[test]
    fn stable_pointers_are_a_notice_without_effect_on_the_code() {
        let d = DcbReport {
            records: 3,
            pointers: Some(p4kr_core::dcb::PointerCount {
                resolved: 2,
                total: 3,
            }),
            ..DcbReport::default()
        };
        let s = dcb_summary(&d, Lang::En);
        assert_eq!(s.code, 0);
        assert_eq!(
            s.notices,
            ["2 of 3 weak pointers named by their owner, 1 kept as a pool index"]
        );
        let plain = dcb_summary(&DcbReport::default(), Lang::En);
        assert!(plain.notices.is_empty());
    }
}
