use super::*;

#[gpui_kit::test]
#[ignore = "requires disposable DROSTJE_RUNTIME_FIXTURE; native issue reader navigation"]
async fn issues_sidebar_reads_related_items_without_changing_the_link(cx: &mut TestAppContext) {
    use crate::tracker::issues::{ReadItem, RelatedItem, Scope, Summary};
    let fixture = open_fixture(cx, None).await;
    let scope = Scope::from_url("https://dev.azure.com/acme/boards").unwrap();
    let id = fixture.state.update(cx, |state, cx| {
        state.set_setting("executables", json!({"az":fixture.data.join("missing-az")}));
        state.new_conversation_in_workspace(None).unwrap();
        let id = state.thread().unwrap().id;
        state
            .set_thread_issue(
                state.project().unwrap().id,
                id,
                crate::model::IssueLink {
                    scope: scope.web_url(),
                    number: 12,
                    title: "Update examples".into(),
                },
                true,
            )
            .unwrap();
        cx.notify();
        id
    });
    settle_frames(cx, &fixture);
    cx.dispatch_action(fixture.window.into(), commands::ToggleThreadIssues);
    let shown = |cx: &mut TestAppContext, selector: &'static str| {
        settle_frames(cx, &fixture);
        VisualTestContext::from_window(fixture.window.into(), cx)
            .debug_bounds(selector)
            .is_some()
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    while !shown(cx, "reader-error") {
        assert!(Instant::now() < deadline, "Missing CLI error was not shown");
        smol::Timer::after(Duration::from_millis(20)).await;
    }
    update_workspace(
        cx,
        fixture.window,
        &fixture.workspace,
        |workspace, _, cx| {
            workspace.present_test_issue(
                id,
                scope.clone(),
                ReadItem {
                    summary: Summary {
                        number: 12,
                        title: "Update examples".into(),
                        kind: "User Story".into(),
                        state: "Active".into(),
                        iteration: None,
                        assignees: vec![],
                        labels: vec![],
                    },
                    body: "Add a worked example".into(),
                    acceptance_criteria: Some("Include the expected result".into()),
                    comments: Ok(crate::tracker::issues::Page {
                        items: vec![],
                        next: None,
                    }),
                    related: vec![RelatedItem {
                        scope: scope.clone(),
                        number: 24,
                        relation: "Child".into(),
                        title: Some("Check examples".into()),
                    }],
                    notes: vec![],
                },
                cx,
            )
        },
    );
    assert!(shown(cx, "reader-article"));
    cx.simulate_keystrokes(fixture.window.into(), "l");
    assert!(shown(cx, "reader-items"));
    cx.simulate_keystrokes(fixture.window.into(), "j enter");
    assert!(shown(cx, "reader-item-24"));
    cx.simulate_keystrokes(fixture.window.into(), "h");
    assert!(shown(cx, "reader-item-12"));
    assert_eq!(
        cx.read(|cx| fixture.state.read(cx).thread().unwrap().issues[0].number),
        12
    );
}

#[gpui_kit::test]
#[ignore = "requires disposable DROSTJE_RUNTIME_FIXTURE; native Issues tracker form, with no provider call"]
async fn issues_tracker_form_accepts_keyboard_input_and_keeps_invalid_values_open(
    cx: &mut TestAppContext,
) {
    let fixture = open_fixture(cx, None).await;
    fixture.state.update(cx, |state, cx| {
        state.set_setting(
            "executables",
            json!({"gh": fixture.data.join("missing-gh")}),
        );
        cx.notify();
    });
    update_workspace(
        cx,
        fixture.window,
        &fixture.workspace,
        |workspace, window, cx| {
            assert!(workspace.state.read(cx).project().is_some());
            workspace.focus_region(Region::Projects, window, cx);
        },
    );
    settle_frames(cx, &fixture);
    cx.dispatch_action(fixture.window.into(), commands::OpenIssues);
    assert!(
        cx.update_window(fixture.window.into(), |_, window, cx| window
            .has_active_dialog(cx))
            .unwrap()
    );
    for _ in 0..15 {
        cx.run_until_parked();
        cx.update_window(fixture.window.into(), |_, window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        })
        .unwrap();
        smol::Timer::after(Duration::from_millis(20)).await;
    }
    cx.update_window(fixture.window.into(), |_, window, cx| {
        window.click("change-tracker", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.simulate_keystrokes(fixture.window.into(), "i n v a l i d secondary-enter");
    cx.run_until_parked();
    assert!(cx.read(|cx| {
        fixture
            .state
            .read(cx)
            .project()
            .unwrap()
            .defaults
            .issue_scope
            .is_none()
    }));
    cx.update_window(fixture.window.into(), |_, window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    })
    .unwrap();
    assert!(
        VisualTestContext::from_window(fixture.window.into(), cx)
            .debug_bounds("issue-error-message")
            .is_some()
    );
    cx.simulate_keystrokes(fixture.window.into(), "secondary-a");
    cx.simulate_input(fixture.window.into(), "https://github.com/acme/board");
    cx.simulate_keystrokes(fixture.window.into(), "secondary-enter");
    until(cx, "saved tracker", Duration::from_secs(5), |cx| {
        fixture
            .state
            .read(cx)
            .project()
            .unwrap()
            .defaults
            .issue_scope
            .as_deref()
            == Some("https://github.com/acme/board")
    })
    .await;
}

#[gpui_kit::test]
#[ignore = "requires disposable DROSTJE_RUNTIME_FIXTURE; creates a local Draft without starting a harness"]
async fn issues_new_conversation_preserves_a_link_and_leaves_the_draft_unsent(
    cx: &mut TestAppContext,
) {
    use crate::tracker::issues::{Detail, Page, Scope, Summary, WorkItemType};

    let fixture = open_fixture(cx, None).await;
    let id = fixture.state.update(cx, |state, cx| {
        let project = state.project().unwrap().id;
        let scope = Scope::from_url("https://dev.azure.com/acme/boards").unwrap();
        state
            .new_conversation_from_issue(
                project,
                &scope,
                &Detail {
                    summary: Summary {
                        number: 12,
                        title: "Update examples".into(),
                        state: "New".into(),
                        kind: "User Story".into(),
                        assignees: Vec::new(),
                        labels: Vec::new(),
                        iteration: None,
                    },
                    body: "Add one example".into(),
                    acceptance_criteria: Some("Show the expected output".into()),
                    comments: Ok(Page {
                        items: Vec::new(),
                        next: None,
                    }),
                    workflow: WorkItemType {
                        name: "User Story".into(),
                        states: Vec::new(),
                        acceptance_criteria: true,
                    },
                    revision: Some(1),
                },
            )
            .unwrap();
        cx.notify();
        let thread = state.conversation_thread().unwrap();
        assert_eq!(thread.issues[0].number, 12);
        assert!(
            thread
                .draft
                .contains("https://dev.azure.com/acme/boards/_workitems/edit/12")
        );
        assert!(thread.draft.contains("Show the expected output"));
        assert!(thread.submission.is_none() && !thread.execution_started);
        let id = thread.id;
        let link = thread.issues[0].clone();
        state
            .set_thread_issue(project, id, link.clone(), true)
            .unwrap();
        assert_eq!(state.conversation_thread().unwrap().issues, [link]);
        id
    });
    until(cx, "issue Draft written", Duration::from_secs(5), |cx| {
        fixture.state.read(cx).pending_writes == 0
    })
    .await;
    let snapshot = fixture.store.snapshot().await.unwrap();
    let saved = snapshot
        .threads
        .iter()
        .find(|thread| thread.id == id)
        .unwrap();
    assert_eq!(saved.issues.len(), 1);
    assert!(saved.draft.contains("Add one example"));
}

#[gpui_kit::test]
#[ignore = "requires disposable DROSTJE_RUNTIME_FIXTURE; keyboard-driven sprint selection with unavailable Azure CLI"]
async fn issues_current_sprint_can_be_selected_by_keyboard(cx: &mut TestAppContext) {
    let fixture = open_fixture(cx, None).await;
    update_workspace(
        cx,
        fixture.window,
        &fixture.workspace,
        |workspace, window, cx| {
            workspace.state.update(cx, |state, cx| {
                let project = state.project().unwrap().id;
                state
                    .set_issue_scope(project, "https://dev.azure.com/acme/boards", "Web Team")
                    .unwrap();
                state.set_setting(
                    "executables",
                    json!({"az": fixture.data.join("missing-az")}),
                );
                cx.notify();
            });
            workspace.focus_region(Region::Projects, window, cx);
        },
    );
    settle_frames(cx, &fixture);
    cx.dispatch_action(fixture.window.into(), commands::OpenIssues);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        settle_frames(cx, &fixture);
        let mut visual = VisualTestContext::from_window(fixture.window.into(), cx);
        if visual.debug_bounds("current-sprint-available").is_some() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Azure sprint controls did not load"
        );
        smol::Timer::after(Duration::from_millis(20)).await;
    }
    cx.update_window(fixture.window.into(), |_, window, cx| {
        for _ in 0..15 {
            if window.find("current-sprint").focused() == Some(true) {
                break;
            }
            window.press("tab", cx);
        }
        assert_eq!(window.find("current-sprint").focused(), Some(true));
        window.press("space", cx);
    })
    .unwrap();
    loop {
        settle_frames(cx, &fixture);
        cx.update_window(fixture.window.into(), |_, window, cx| {
            window.render_frame(cx)
        })
        .unwrap();
        let mut visual = VisualTestContext::from_window(fixture.window.into(), cx);
        if visual.debug_bounds("current-sprint-active").is_some() {
            break;
        }
        assert!(Instant::now() < deadline, "Current sprint was not selected");
        smol::Timer::after(Duration::from_millis(20)).await;
    }
    let snapshot = fixture.store.snapshot().await.unwrap();
    assert_eq!(
        snapshot.projects[0].defaults.azure_sprint_team.as_deref(),
        Some("Web Team")
    );
}
