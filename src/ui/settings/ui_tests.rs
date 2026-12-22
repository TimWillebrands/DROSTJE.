use crate::{
    app::{AppState, Bootstrap, EditingMode},
    store::Store,
    ui::{
        commands,
        conversation::{RAIN_SETTING, Rain, RainKnob},
        workspace::Workspace,
    },
};
use gpui_kit::{
    AnyWindowHandle, AppContext, Entity, Focusable, ScrollDelta, TestAppContext,
    component::{Root, Theme, ThemeMode, WindowExt},
    point, px,
    test::TestWindowExt,
};
use uuid::Uuid;

fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<AppState>, Entity<Workspace>) {
    cx.dispatcher.allow_parking();
    let directory = std::env::temp_dir().join(format!("drostje-settings-ui-{}", Uuid::new_v4()));
    let store = Store::open(directory.join("ui")).unwrap();
    let snapshot = smol::block_on(store.snapshot()).unwrap();
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::ui::theme::initialize(None, Some(&directory), cx);
        commands::bind_keys(cx);
    });
    let state = cx.new(|cx| {
        AppState::new(
            Bootstrap {
                data_dir: directory.clone(),
                store,
                snapshot,
                diagnostics: Default::default(),
                repositories: Default::default(),
                browser_tools: None,
            },
            cx,
        )
    });
    state.update(cx, |state, _| {
        state.set_editing_mode(EditingMode::Vim);
        state.set_setting(
            "factory_data_root",
            serde_json::json!(directory.join("factory")),
        );
    });
    let mut workspace = None;
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| Workspace::new(state.clone(), window, cx));
        workspace = Some(view.clone());
        let content = cx.new(|_| crate::ui::workspace::WorkspaceRoot::new(view));
        Root::new(content, window, cx)
    });
    (
        window.into(),
        state,
        workspace.expect("the window builds its workspace"),
    )
}

fn open_settings(cx: &mut TestAppContext, window: AnyWindowHandle, workspace: &Entity<Workspace>) {
    cx.dispatch_action(window, commands::Settings);
    cx.run_until_parked();
    render(cx, window);
    assert!(
        cx.read(|cx| workspace.read(cx).dialog.is_some()),
        "Settings opens"
    );
}

fn render(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .unwrap();
}

fn typed(cx: &mut TestAppContext, workspace: &Entity<Workspace>, knob: RainKnob) -> String {
    cx.read(|cx| {
        workspace
            .read(cx)
            .dialog
            .as_ref()
            .expect("Settings is open")
            .read(cx)
            .value(knob.field(), cx)
    })
}

fn type_into(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    workspace: &Entity<Workspace>,
    knob: RainKnob,
    text: &str,
) {
    focus(cx, window, workspace, knob);
    cx.simulate_keystrokes(window, "secondary-a backspace");
    cx.update_window(window, |_, window, cx| window.input(text, cx))
        .unwrap();
    cx.run_until_parked();
}

fn focus(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    workspace: &Entity<Workspace>,
    knob: RainKnob,
) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let input = workspace
            .read(cx)
            .dialog
            .as_ref()
            .expect("Settings is open")
            .read(cx)
            .fields
            .iter()
            .find(|field| field.key == knob.field())
            .expect("a field per rain knob")
            .input
            .clone();
        window.focus(&input.focus_handle(cx), cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn dialog_error(cx: &mut TestAppContext, workspace: &Entity<Workspace>) -> Option<String> {
    cx.read(|cx| {
        workspace
            .read(cx)
            .dialog
            .as_ref()
            .expect("Settings is open")
            .read(cx)
            .error
            .clone()
    })
}

fn saved(cx: &mut TestAppContext, state: &Entity<AppState>) -> Rain {
    cx.read(|cx| Rain::from_setting(state.read(cx).snapshot.settings.get(RAIN_SETTING)))
}

fn save_from_select(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        for _ in 0..64 {
            if window.find("dialog-confirm").focused() == Some(true) {
                break;
            }
            window.press("shift-tab", cx);
        }
        assert_eq!(window.find("dialog-confirm").focused(), Some(true));
        window.press("space", cx);
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn editing_mode_changes_only_after_saving_settings(cx: &mut TestAppContext) {
    let (window, state, workspace) = open(cx);
    for (before, motion, after) in [
        (EditingMode::Vim, "up", EditingMode::Standard),
        (EditingMode::Standard, "down", EditingMode::Vim),
    ] {
        open_settings(cx, window, &workspace);
        cx.update_window(window, |_, window, cx| {
            let select = workspace
                .read(cx)
                .dialog
                .as_ref()
                .unwrap()
                .read(cx)
                .select(EditingMode::KEY)
                .unwrap();
            assert_eq!(
                select.read(cx).selected_value().map(String::as_str),
                Some(before.saved())
            );
            let focus = select.focus_handle(cx);
            for _ in 0..64 {
                if focus.is_focused(window) {
                    break;
                }
                window.press("tab", cx);
            }
            assert!(focus.is_focused(window), "Tab reaches Editing mode");
            window.press("enter", cx);
            window.press(motion, cx);
            window.press("enter", cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(cx.read(|cx| state.read(cx).editing_mode()), Some(before));
        save_from_select(cx, window);
        assert!(cx.read(|cx| workspace.read(cx).dialog.is_none()));
        assert_eq!(cx.read(|cx| state.read(cx).editing_mode()), Some(after));
    }
}

#[gpui_kit::test]
fn pstack_settings_are_searchable_and_saved_from_the_keyboard(cx: &mut TestAppContext) {
    use crate::app::pstack::{Delegation, Preferences};

    let (window, state, workspace) = open(cx);
    state.update(cx, |state, _| {
        state.set_setting("factory_data_root", serde_json::json!("relative"));
    });
    open_settings(cx, window, &workspace);
    cx.update_window(window, |_, window, cx| {
        window.simulate_next_frame(cx);
        window.render_frame(cx);
        for _ in 0..8 {
            if window.has_focused_input(cx) {
                break;
            }
            window.press("tab", cx);
        }
        assert!(window.has_focused_input(cx), "Tab reaches Settings search");
        window.input("cootje mode", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            Theme::change(mode, Some(window), cx);
            window.render_frame(cx);
            assert!(window.find("pstack_enabled").visible(), "{mode:?}");
        }
    })
    .unwrap();
    for (key, steps) in [
        ("pstack_enabled", 1),
        ("pstack_delegation", 1),
        ("pstack_worker", 1),
        ("pstack_reviewer", 2),
    ] {
        cx.update_window(window, |_, window, cx| {
            let focus = workspace
                .read(cx)
                .dialog
                .as_ref()
                .unwrap()
                .read(cx)
                .select(key)
                .unwrap()
                .focus_handle(cx);
            for _ in 0..16 {
                if focus.is_focused(window) {
                    break;
                }
                window.press("tab", cx);
            }
            assert!(focus.is_focused(window), "Tab reaches {key}");
            window.press("enter", cx);
            for _ in 0..steps {
                window.press("down", cx);
            }
            window.press("enter", cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
    assert_eq!(
        cx.read(|cx| Preferences::load(state.read(cx))),
        Preferences::default()
    );
    save_from_select(cx, window);
    assert_eq!(
        dialog_error(cx, &workspace).as_deref(),
        Some("Factory data root must be an absolute path.")
    );
    assert_eq!(
        cx.read(|cx| Preferences::load(state.read(cx))),
        Preferences::default()
    );
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.simulate_next_frame(cx);
        window.render_frame(cx);
        assert!(window.find("factory_data_root").visible());
        assert!(window.has_focused_input(cx));
        window.press("secondary-a", cx);
        let root = state.read(cx).data_dir.join("factory");
        window.input(root.to_str().unwrap(), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "secondary-enter");
    cx.run_until_parked();
    assert!(cx.read(|cx| workspace.read(cx).dialog.is_none()));
    let saved = Preferences {
        enabled: false,
        delegation: Delegation::Parallel,
        worker: Some("omp".into()),
        reviewer: Some("pi".into()),
    };
    assert_eq!(cx.read(|cx| Preferences::load(state.read(cx))), saved);
    open_settings(cx, window, &workspace);
    assert_eq!(
        cx.read(|cx| {
            workspace
                .read(cx)
                .dialog
                .as_ref()
                .unwrap()
                .read(cx)
                .pstack_preferences(cx)
        }),
        saved
    );
}

#[gpui_kit::test]
fn rain_settings_are_typed_checked_and_saved_from_the_keyboard(cx: &mut TestAppContext) {
    let (window, state, workspace) = open(cx);
    open_settings(cx, window, &workspace);
    for knob in RainKnob::ALL {
        assert_eq!(
            typed(cx, &workspace, knob),
            knob.shown(knob.default_value())
        );
    }
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        cx.update_window(window, |_, window, cx| {
            Theme::change(mode, Some(window), cx);
            window.render_frame(cx);
            assert!(window.try_find("rain_tracer_chance").is_some(), "{mode:?}");
            assert!(
                window.try_find("restore-rain-defaults").is_some(),
                "{mode:?}"
            );
        })
        .unwrap();
    }

    type_into(cx, window, &workspace, RainKnob::TracerChance, "30");
    cx.simulate_keystrokes(window, "secondary-enter");
    cx.run_until_parked();
    render(cx, window);
    assert!(
        cx.read(|cx| workspace.read(cx).dialog.is_some()),
        "an out-of-range value keeps Settings open"
    );
    assert_eq!(
        dialog_error(cx, &workspace).as_deref(),
        Some("Outline tracing chance (%) takes 0.0 to 25.0.")
    );
    assert_eq!(saved(cx, &state), Rain::default(), "nothing is saved");

    type_into(cx, window, &workspace, RainKnob::TracerChance, "6.5");
    render(cx, window);
    assert_eq!(
        dialog_error(cx, &workspace),
        None,
        "typing clears the field's error"
    );
    cx.update_window(window, |_, window, cx| {
        let slider = workspace
            .read(cx)
            .dialog
            .as_ref()
            .unwrap()
            .read(cx)
            .fields
            .iter()
            .find(|field| field.key == "rain_tracer_chance")
            .unwrap()
            .slider
            .clone()
            .unwrap();
        assert_eq!(slider.read(cx).value().start(), 6.5);
        let id = ("slider", slider.entity_id());
        for _ in 0..32 {
            window.render_frame(cx);
            if window.find(id).visible() {
                break;
            }
            window.scroll(
                "dialog-body",
                ScrollDelta::Pixels(point(px(0.), px(-160.))),
                cx,
            );
        }
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(typed(cx, &workspace, RainKnob::TracerChance), "12.5");
    type_into(cx, window, &workspace, RainKnob::Opacity, "72");
    type_into(cx, window, &workspace, RainKnob::CornerOpacity, "18");
    type_into(cx, window, &workspace, RainKnob::Speed, "200");
    cx.simulate_keystrokes(window, "up");
    cx.run_until_parked();
    assert_eq!(
        typed(cx, &workspace, RainKnob::Speed),
        "205",
        "Up steps by 5"
    );

    cx.simulate_keystrokes(window, "secondary-enter");
    cx.run_until_parked();
    assert!(
        cx.read(|cx| workspace.read(cx).dialog.is_none()),
        "Save closes Settings"
    );
    let rain = saved(cx, &state);
    assert_eq!(rain.get(RainKnob::TracerChance), 12.5);
    assert_eq!(rain.get(RainKnob::Speed), 205.);
    assert_eq!(rain.get(RainKnob::Opacity), 72.);
    assert_eq!(rain.get(RainKnob::CornerOpacity), 18.);
    assert_eq!(rain.get(RainKnob::Linger), RainKnob::Linger.default_value());

    open_settings(cx, window, &workspace);
    assert_eq!(typed(cx, &workspace, RainKnob::TracerChance), "12.5");
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        for _ in 0..24 {
            if window.find("restore-rain-defaults").visible() {
                break;
            }
            window.scroll(
                "dialog-body",
                ScrollDelta::Pixels(point(px(0.), px(-240.))),
                cx,
            );
            window.render_frame(cx);
        }
        window.click("restore-rain-defaults", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(typed(cx, &workspace, RainKnob::TracerChance), "2.8");
    assert_eq!(typed(cx, &workspace, RainKnob::Speed), "100");
    assert_eq!(
        saved(cx, &state).get(RainKnob::Speed),
        205.,
        "filling in defaults waits for Save"
    );
    focus(cx, window, &workspace, RainKnob::Speed);
    cx.simulate_keystrokes(window, "secondary-enter");
    cx.run_until_parked();
    assert_eq!(saved(cx, &state), Rain::default());
}

#[gpui_kit::test]
fn rain_fields_are_disabled_while_storage_is_read_only(cx: &mut TestAppContext) {
    let (window, state, workspace) = open(cx);
    state.update(cx, |state, cx| {
        state.storage_error = Some("disk full".into());
        cx.notify();
    });
    open_settings(cx, window, &workspace);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("rain_speed").is_some());
    })
    .unwrap();
    cx.simulate_keystrokes(window, "secondary-enter");
    cx.run_until_parked();
    assert!(
        cx.read(|cx| workspace.read(cx).dialog.is_some()),
        "Save stays unavailable while storage is read-only"
    );
    assert_eq!(
        cx.read(|cx| state.read(cx).snapshot.settings.get(RAIN_SETTING).cloned()),
        None
    );
}
