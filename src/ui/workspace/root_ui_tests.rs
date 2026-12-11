use crate::{
    app::{AppState, Bootstrap, EditingMode},
    store::Store,
    ui::{commands, workspace::WorkspaceRoot},
};
use gpui_kit::{
    AnyWindowHandle, AppContext, Entity, TestAppContext,
    component::{Root, WindowExt, dialog::Dialog, notification::Notification},
    test::TestWindowExt,
};
use std::path::PathBuf;
use uuid::Uuid;

struct TestDirectory(PathBuf);

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(
    cx: &mut TestAppContext,
    saved_mode: Option<EditingMode>,
) -> (TestDirectory, AnyWindowHandle, Entity<AppState>) {
    cx.dispatcher.allow_parking();
    let directory = std::env::temp_dir().join(format!("drostje-workspace-ui-{}", Uuid::new_v4()));
    let store = Store::open(directory.join("ui")).unwrap();
    if let Some(mode) = saved_mode {
        smol::block_on(store.set_setting(EditingMode::KEY.into(), mode.saved().into())).unwrap();
    }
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
    let window = cx.add_window(|window, cx| {
        let content = cx.new(|cx| WorkspaceRoot::at_startup(state.clone(), window, cx));
        Root::new(content, window, cx)
    });
    cx.run_until_parked();
    (TestDirectory(directory), window.into(), state)
}

#[gpui_kit::test]
fn first_launch_chooses_standard_with_return(cx: &mut TestAppContext) {
    let (_directory, window, state) = open(cx, None);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("choose-standard").focused(), Some(true));
        window.press("enter", cx);
        assert_eq!(state.read(cx).editing_mode(), Some(EditingMode::Standard));
        assert!(!window.has_active_dialog(cx));
    })
    .unwrap();
}

#[gpui_kit::test]
fn first_launch_chooses_vim_by_tabbing(cx: &mut TestAppContext) {
    let (_directory, window, state) = open(cx, None);
    cx.update_window(window, |_, window, cx| {
        window.press("tab", cx);
        assert_eq!(window.find("choose-vim").focused(), Some(true));
        assert_eq!(state.read(cx).editing_mode(), None);
        window.press("space", cx);
        assert_eq!(state.read(cx).editing_mode(), Some(EditingMode::Vim));
        assert!(!window.has_active_dialog(cx));
    })
    .unwrap();
}

#[gpui_kit::test]
fn startup_skips_the_choice_for_a_saved_mode(cx: &mut TestAppContext) {
    let (_directory, window, state) = open(cx, Some(EditingMode::Vim));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(!window.has_active_dialog(cx));
        assert_eq!(state.read(cx).editing_mode(), Some(EditingMode::Vim));
    })
    .unwrap();
}

#[gpui_kit::test]
fn shutting_down_closes_dialogs_sheets_and_notifications_above_the_saving_screen(
    cx: &mut TestAppContext,
) {
    let (_directory, window, state) = open(cx, Some(EditingMode::Vim));
    cx.update_window(window, |_, window, cx| {
        window.open_dialog(cx, |dialog: Dialog, _, _| dialog.title("Rename Thread"));
        window.push_notification(Notification::new().message("Saved"), cx);
        window.render_frame(cx);
        assert!(window.has_active_dialog(cx));
        assert_eq!(window.notifications(cx).len(), 1);
    })
    .unwrap();
    state.update(cx, |state, cx| {
        state.shutting_down = true;
        cx.notify();
    });
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            !window.has_active_dialog(cx),
            "no dialog above the saving screen"
        );
        assert!(!window.has_active_sheet(cx));
        assert!(window.notifications(cx).is_empty());
    })
    .unwrap();
    cx.run_until_parked();
}
