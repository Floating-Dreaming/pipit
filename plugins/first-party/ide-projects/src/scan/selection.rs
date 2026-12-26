//! Project query ranking and scope filtering.

use super::diagnostics::QueryDiagnostics;
use super::{Project, project_order};

#[cfg(test)]
pub(crate) fn select_projects(
    projects: &[Project],
    scope_id: &str,
    query: &str,
    limit: u16,
) -> Vec<Project> {
    select_projects_with_diagnostics(projects, scope_id, query, limit).0
}

pub(crate) fn select_projects_with_diagnostics(
    projects: &[Project],
    scope_id: &str,
    query: &str,
    limit: u16,
) -> (Vec<Project>, QueryDiagnostics) {
    let scanned_projects = projects.len();
    let tokens: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let limit = usize::from(limit.clamp(1, 50));
    let mut ranked: Vec<_> = projects
        .iter()
        .filter(|project| project.provider.scope_matches(scope_id))
        .filter_map(|project| {
            let score = search_score(project, &tokens)?;
            Some((score, project))
        })
        .collect();
    ranked.sort_by(|(left_score, left), (right_score, right)| {
        right_score
            .cmp(left_score)
            .then_with(|| project_order(left, right))
    });
    let selected: Vec<Project> = ranked
        .into_iter()
        .take(limit)
        .map(|(_, project)| project.clone())
        .collect();
    let query_diagnostics = QueryDiagnostics {
        scanned_projects,
        selected_projects: selected.len(),
        filtered_out: scanned_projects.saturating_sub(selected.len()),
    };
    (selected, query_diagnostics)
}

pub(super) fn search_score(project: &Project, tokens: &[String]) -> Option<i32> {
    if tokens.is_empty() {
        return Some(100 + i32::from(project.active_rank));
    }
    let name = project.name.to_lowercase();
    let path = project.path.replace('\\', "/").to_lowercase();
    let components: Vec<_> = path.split('/').filter(|part| !part.is_empty()).collect();
    let provider_text = format!(
        "{} {} {}",
        project.provider.id, project.provider.label, project.source
    )
    .to_lowercase();
    let mut total = 0;
    for token in tokens {
        let score = if name == *token {
            120
        } else if name.starts_with(token) {
            95
        } else if name.contains(token) {
            75
        } else if components.contains(&token.as_str()) {
            65
        } else if path.contains(token) {
            45
        } else if provider_text.contains(token) {
            25
        } else {
            return None;
        };
        total += score;
    }
    Some(total)
}
