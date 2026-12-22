use super::*;

#[gpui_kit::test]
#[ignore = "requires disposable DROSTJE_RUNTIME_FIXTURE; real Conversation buffers and focus"]
async fn thread_groups_fold_without_hiding_the_selected_subagent(cx: &mut TestAppContext) {
    let fixture = open_fixture(cx, None).await;
    let parent = new_conversation(cx, &fixture).await;
    let sibling = ThreadId::new_v4();
    let selected = ThreadId::new_v4();
    fixture.state.update(cx, |state, cx| {
        for id in [sibling, selected] {
            let mut child = state.thread().unwrap().clone();
            child.id = id;
            child.title = format!("Child {id}");
            child.subagent = Some(crate::model::SubagentLink {
                parent,
                request_id: id.to_string(),
                turn: None,
            });
            state.insert_test_subagent(child);
        }
        state.select_thread(selected);
        cx.notify();
    });
    update_workspace(
        cx,
        fixture.window,
        &fixture.workspace,
        |workspace, window, cx| {
            workspace.focus_region(Region::Thread, window, cx);
        },
    );
    until(
        cx,
        "selected Subagent buffer",
        Duration::from_secs(15),
        |cx| {
            fixture
                .workspace
                .read(cx)
                .editor
                .as_ref()
                .is_some_and(|editor| {
                    editor.read(cx).active_key() == Some(&DraftKey::Thread(selected))
                })
        },
    )
    .await;
    let press = |cx: &mut TestAppContext, fixture: &Fixture, keys: &str| {
        cx.update_window(fixture.window.into(), |_, window, _| {
            window.activate_window()
        })
        .unwrap();
        cx.run_until_parked();
        cx.simulate_keystrokes(fixture.window.into(), keys);
        cx.run_until_parked();
    };
    let visible = |cx: &mut TestAppContext, fixture: &Fixture, id: ThreadId| {
        cx.update_window(fixture.window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.try_find(format!("thread-{id}")).is_some()
        })
        .unwrap()
    };
    press(cx, &fixture, "secondary-1 h h");
    assert_eq!(
        cx.read(|cx| fixture.workspace.read(cx).cursor),
        Some(Row::Thread(parent))
    );
    assert!(visible(cx, &fixture, parent));
    assert!(visible(cx, &fixture, selected));
    assert!(!visible(cx, &fixture, sibling));
    press(cx, &fixture, "secondary-2 secondary-1");
    assert_eq!(
        cx.read(|cx| fixture.workspace.read(cx).cursor),
        Some(Row::Thread(selected))
    );
    press(cx, &fixture, "left l");
    assert!(visible(cx, &fixture, sibling));
    assert_eq!(
        cx.read(|cx| fixture.state.read(cx).selected_thread),
        Some(selected)
    );
    press(cx, &fixture, "secondary-2");
    quit(cx, &fixture).await;
}
