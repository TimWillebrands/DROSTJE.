use super::*;
use crate::app::EditingMode;
use gpui_kit::component::dialog::DialogFooter;

impl WorkspaceRoot {
    pub(crate) fn at_startup(
        state: Entity<AppState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let workspace = cx.new(|cx| Workspace::new(state.clone(), window, cx));
        if state.read(cx).editing_mode().is_none() {
            window.defer(cx, move |window, cx| choose_editing_mode(state, window, cx));
        }
        Self::new(workspace)
    }
}

fn choose_editing_mode(state: Entity<AppState>, window: &mut Window, cx: &mut App) {
    let standard = cx.focus_handle();
    let initial_focus = standard.clone();
    let vim = cx.focus_handle();
    window.open_dialog(cx, move |dialog, _, _| {
        let choose = |mode: EditingMode, button: Button| {
            let state = state.clone();
            button.on_click(move |_, window, cx| {
                save_mode(&state, mode, cx);
                window.close_dialog(cx);
            })
        };
        let confirm = state.clone();
        let vim_focus = vim.clone();
        dialog
            .centered()
            .title("Choose your editing mode")
            .child("Standard lets you type directly into a Draft. Vim uses Insert and Normal modes. You can change this in Settings.")
            .close_button(false)
            .overlay_closable(false)
            .footer(
                DialogFooter::new()
                    .child(choose(
                        EditingMode::Standard,
                        Button::new("choose-standard")
                            .label("Use Standard")
                            .primary()
                            .track_focus(&standard),
                    ))
                    .child(choose(
                        EditingMode::Vim,
                        Button::new("choose-vim").label("Use Vim").track_focus(&vim),
                    )),
            )
            .on_ok(move |_, window, cx| {
                let mode = if vim_focus.is_focused(window) {
                    EditingMode::Vim
                } else {
                    EditingMode::Standard
                };
                save_mode(&confirm, mode, cx);
                true
            })
    });
    initial_focus.focus(window, cx);
}

fn save_mode(state: &Entity<AppState>, mode: EditingMode, cx: &mut App) {
    state.update(cx, |state, cx| {
        state.set_editing_mode(mode);
        cx.notify();
    });
}
