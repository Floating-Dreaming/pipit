//! Unit tests for `kernel::navigation`.

use super::*;
use crate::commands::Action;
use crate::kernel::query::{assemble_scoped_rows, plan_scope_selection};
use crate::kernel::test_support::*;
use crate::settings::AppSettings;
use std::collections::HashMap;

#[test]
fn row_clicked_routes_hints_scopes_plain_and_detail_results() {
    let mut hints = HashMap::new();
    hints.insert(900, "com.pipit.translate:translate".to_owned());
    let mut more_scopes = HashMap::new();
    more_scopes.insert(901, "files".to_owned());

    let mut detail_result = result(Action::CopyText("Hello".into()), "你好");
    detail_result.item.id = dynamic_result_id(0);
    detail_result.plugin_id = Some("com.pipit.translate".into());
    let mut plain_result = result(Action::CopyText("plain".into()), "plain");
    plain_result.item.id = dynamic_result_id(1);
    plain_result.plugin_id = Some("com.pipit.translate".into());
    let host_result = result(Action::CopyText("host".into()), "host");

    let mut detail_item = dynamic_item("r1", "你好");
    detail_item.detail = Some(sample_dynamic_detail());
    let items = vec![detail_item, dynamic_item("r2", "plain")];
    let current_results = vec![
        detail_result.clone(),
        plain_result.clone(),
        host_result.clone(),
    ];

    assert_eq!(
        row_clicked_target(
            900,
            &hints,
            &more_scopes,
            &current_results,
            Some("com.pipit.translate"),
            &items,
        ),
        RowClickedTarget::SourceHint("com.pipit.translate:translate".into())
    );
    let mut colliding_hints = hints.clone();
    colliding_hints.insert(
        detail_result.item.id,
        "com.pipit.translate:translate".into(),
    );
    assert_eq!(
        row_clicked_target(
            detail_result.item.id,
            &colliding_hints,
            &more_scopes,
            &current_results,
            Some("com.pipit.translate"),
            &items,
        ),
        RowClickedTarget::SourceHint("com.pipit.translate:translate".into())
    );
    assert_eq!(
        row_clicked_target(
            901,
            &hints,
            &more_scopes,
            &current_results,
            Some("com.pipit.translate"),
            &items,
        ),
        RowClickedTarget::BrowseScope("files".into())
    );
    assert_eq!(
        row_clicked_target(
            detail_result.item.id,
            &HashMap::new(),
            &HashMap::new(),
            &current_results,
            Some("com.pipit.translate"),
            &items,
        ),
        RowClickedTarget::DynamicDetail
    );
    // RowActivated stays on the plain activation path for the same key.
    assert_eq!(
        row_activation_target(detail_result.item.id, &HashMap::new(), &HashMap::new()),
        RowActivationTarget::Result
    );
    // Results without detail (including host results) activate normally.
    for key in [
        plain_result.item.id,
        host_result.item.id,
        detail_result.item.id,
    ] {
        let owner = (key != host_result.item.id).then_some("com.pipit.translate");
        if key == detail_result.item.id {
            // wrong owner must not open the detail
            assert_eq!(
                row_clicked_target(
                    key,
                    &HashMap::new(),
                    &HashMap::new(),
                    &current_results,
                    Some("com.other.plugin"),
                    &items,
                ),
                RowClickedTarget::ActivateResult
            );
        } else {
            assert_eq!(
                row_clicked_target(
                    key,
                    &HashMap::new(),
                    &HashMap::new(),
                    &current_results,
                    owner,
                    &items,
                ),
                RowClickedTarget::ActivateResult
            );
        }
    }
    assert_eq!(dynamic_result_index(dynamic_result_id(4)), Some(4));
    assert_eq!(dynamic_result_index(42), None);
}

#[test]
fn source_hint_activation_targets_plugin_scope_and_preserves_query() {
    let registry = v5_translate_registry(true);
    let settings = AppSettings::default();
    let resolved = all_resolved("你好");
    let local = local_results(1);
    let (rows, more_scopes, hints) =
        assemble_scoped_rows(&local, &settings, &registry, &resolved, false, "你好");
    let hint_key = *hints.keys().next().expect("hint row key");
    let target_scope = hints.get(&hint_key).cloned().unwrap();
    assert!(
        !local.iter().any(|result| result.item.id == hint_key),
        "hint key is not a local result"
    );
    assert!(rows.iter().any(|row| row.id == hint_key));

    let activation = super::row_activation_target(hint_key, &hints, &more_scopes);
    assert_eq!(
        activation,
        super::RowActivationTarget::SourceHint(target_scope.clone())
    );
    let mut colliding_more = more_scopes.clone();
    colliding_more.insert(hint_key, "files".into());
    assert_eq!(
        super::row_activation_target(hint_key, &hints, &colliding_more),
        super::RowActivationTarget::SourceHint(target_scope.clone())
    );

    let plan = plan_scope_selection(&registry, "all", "你好", &target_scope);
    assert_eq!(plan.target_scope_id, "com.pipit.translate:translate");
    assert!(!plan.replaced_query);
    assert_eq!(plan.updated_query, "你好");
    assert_eq!(plan.needle, "你好");

    let long_query = format!("{} 完整的查询", "长".repeat(60));
    let plan = plan_scope_selection(&registry, "all", &long_query, &target_scope);
    assert_eq!(plan.updated_query, long_query);
    assert_eq!(plan.needle, long_query);

    let spaced = format!("  {}  ", "长".repeat(60));
    let plan = plan_scope_selection(&registry, "all", &spaced, &target_scope);
    assert_eq!(plan.updated_query, spaced);
    assert_eq!(plan.needle, "长".repeat(60));

    assert_eq!(
        super::row_activation_target(local[0].item.id, &hints, &more_scopes),
        super::RowActivationTarget::Result
    );
}

#[test]
fn source_hint_rows_ignore_secondary_activation() {
    let registry = v5_translate_registry(true);
    let settings = AppSettings::default();
    let resolved = all_resolved("你好");
    let local = local_results(1);
    let (_rows, _more_scopes, hints) =
        assemble_scoped_rows(&local, &settings, &registry, &resolved, false, "你好");
    let hint_key = *hints.keys().next().unwrap();
    assert_eq!(
        super::secondary_activation_target(&local, &hints, hint_key),
        super::SecondaryActivationTarget::SourceHint
    );
    assert!(matches!(
        super::secondary_activation_target(&local, &hints, local[0].item.id),
        super::SecondaryActivationTarget::Result(Some(_))
    ));
}
