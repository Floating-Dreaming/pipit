//! Scan and query diagnostics counters.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ScanDiagnostics {
    pub candidate_files: usize,
    pub candidates_missing: usize,
    pub permission_denied: usize,
    pub read_errors: usize,
    pub unrecognized_format: usize,
    pub parsed_zero: usize,
    pub parsed_paths: usize,
    pub rejected_paths: usize,
    pub projects: usize,
    pub db_missing: usize,
    pub db_denied: usize,
    pub db_no_key: usize,
    pub db_ok: usize,
    pub db_locked: usize,
    pub db_timeout: usize,
    pub db_corrupt: usize,
    pub db_oversize: usize,
    pub db_invalid: usize,
    pub db_budget: usize,
    pub metadata_checks: usize,
    pub metadata_missing: usize,
    pub metadata_denied: usize,
    pub metadata_other: usize,
    pub metadata_kind: usize,
    pub metadata_limited: usize,
    pub zed_ok: usize,
    pub zed_missing: usize,
    pub zed_denied: usize,
    pub zed_locked: usize,
    pub zed_corrupt: usize,
    pub zed_oversize: usize,
    pub zed_timeout: usize,
    pub zed_schema: usize,
    pub zed_rejected: usize,
    pub sublime_ok: usize,
    pub sublime_missing: usize,
    pub sublime_denied: usize,
    pub sublime_corrupt: usize,
    pub sublime_truncated: usize,
    pub sublime_unsupported: usize,
    pub sublime_read_errors: usize,
    pub sublime_rejected: usize,
}

impl ScanDiagnostics {
    pub(super) fn inc(field: &mut usize) {
        *field = field.saturating_add(1);
    }

    pub(super) fn record_read_error(&mut self, error: &str) {
        match classify_host_error(error) {
            HostErrorKind::Denied => Self::inc(&mut self.permission_denied),
            HostErrorKind::Missing => Self::inc(&mut self.candidates_missing),
            HostErrorKind::Other => Self::inc(&mut self.read_errors),
        }
    }

    pub(super) fn merge(&mut self, other: &ScanDiagnostics) {
        macro_rules! merge_fields {
            ($($field:ident),* $(,)?) => {
                $(self.$field = self.$field.saturating_add(other.$field);)*
            };
        }
        merge_fields!(
            candidate_files,
            candidates_missing,
            permission_denied,
            read_errors,
            unrecognized_format,
            parsed_zero,
            parsed_paths,
            rejected_paths,
            projects,
            db_missing,
            db_denied,
            db_no_key,
            db_ok,
            db_locked,
            db_timeout,
            db_corrupt,
            db_oversize,
            db_invalid,
            db_budget,
            metadata_checks,
            metadata_missing,
            metadata_denied,
            metadata_other,
            metadata_kind,
            metadata_limited,
            zed_ok,
            zed_missing,
            zed_denied,
            zed_locked,
            zed_corrupt,
            zed_oversize,
            zed_timeout,
            zed_schema,
            zed_rejected,
            sublime_ok,
            sublime_missing,
            sublime_denied,
            sublime_corrupt,
            sublime_truncated,
            sublime_unsupported,
            sublime_read_errors,
            sublime_rejected,
        );
    }

    pub(crate) fn summary(&self) -> String {
        format!(
            "candidate_files={} candidates_missing={} permission_denied={} read_errors={} \
             unrecognized_format={} parsed_zero={} parsed_paths={} rejected_paths={} projects={} \
             db_missing={} db_denied={} db_no_key={} db_ok={} db_locked={} db_timeout={} \
             db_corrupt={} db_oversize={} db_invalid={} db_budget={} \
             metadata_checks={} metadata_missing={} metadata_denied={} metadata_other={} \
             metadata_kind={} metadata_limited={} \
             zed_ok={} zed_missing={} zed_denied={} zed_locked={} zed_corrupt={} zed_oversize={} \
             zed_timeout={} zed_schema={} zed_rejected={} \
             sublime_ok={} sublime_missing={} sublime_denied={} sublime_corrupt={} \
             sublime_truncated={} sublime_unsupported={} sublime_read_errors={} \
             sublime_rejected={}",
            self.candidate_files,
            self.candidates_missing,
            self.permission_denied,
            self.read_errors,
            self.unrecognized_format,
            self.parsed_zero,
            self.parsed_paths,
            self.rejected_paths,
            self.projects,
            self.db_missing,
            self.db_denied,
            self.db_no_key,
            self.db_ok,
            self.db_locked,
            self.db_timeout,
            self.db_corrupt,
            self.db_oversize,
            self.db_invalid,
            self.db_budget,
            self.metadata_checks,
            self.metadata_missing,
            self.metadata_denied,
            self.metadata_other,
            self.metadata_kind,
            self.metadata_limited,
            self.zed_ok,
            self.zed_missing,
            self.zed_denied,
            self.zed_locked,
            self.zed_corrupt,
            self.zed_oversize,
            self.zed_timeout,
            self.zed_schema,
            self.zed_rejected,
            self.sublime_ok,
            self.sublime_missing,
            self.sublime_denied,
            self.sublime_corrupt,
            self.sublime_truncated,
            self.sublime_unsupported,
            self.sublime_read_errors,
            self.sublime_rejected
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HostErrorKind {
    Missing,
    Denied,
    Other,
}

pub(super) fn classify_host_error(error: &str) -> HostErrorKind {
    let lower = error.to_ascii_lowercase();
    if lower.contains("filesystem_read")
        || lower.contains("permission")
        || lower.contains("denied")
        || lower.contains("not allowed")
    {
        HostErrorKind::Denied
    } else if lower.contains("does not exist")
        || lower.contains("not found")
        || lower.contains("missing")
        || lower.contains("not a file")
        || lower.contains("not a directory")
        || lower.contains("inaccessible")
    {
        HostErrorKind::Missing
    } else {
        HostErrorKind::Other
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct QueryDiagnostics {
    pub scanned_projects: usize,
    pub selected_projects: usize,
    pub filtered_out: usize,
}

impl QueryDiagnostics {
    pub(crate) fn summary(&self) -> String {
        format!(
            "query_scanned_projects={} query_selected_projects={} query_filtered_out={}",
            self.scanned_projects, self.selected_projects, self.filtered_out
        )
    }
}
