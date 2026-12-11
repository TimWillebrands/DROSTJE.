use super::{AppState, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditingMode {
    Standard,
    Vim,
}

impl EditingMode {
    pub const KEY: &str = "editing_mode";

    pub fn saved(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Vim => "vim",
        }
    }

    pub fn from_saved(value: &str) -> Option<Self> {
        match value {
            "standard" => Some(Self::Standard),
            "vim" => Some(Self::Vim),
            _ => None,
        }
    }
}

impl AppState {
    pub fn editing_mode(&self) -> Option<EditingMode> {
        self.snapshot
            .settings
            .get(EditingMode::KEY)?
            .as_str()
            .and_then(EditingMode::from_saved)
    }

    pub fn set_editing_mode(&mut self, mode: EditingMode) {
        if self.editing_mode() != Some(mode) {
            self.set_setting(EditingMode::KEY, Value::from(mode.saved()));
        }
    }
}
