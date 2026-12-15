//! 应用主窗口壳层模块：`MainShellView`、`TitleBar`、`Sidebar`。

pub mod main_shell;
pub mod sidebar;
pub mod titlebar;
mod uninstall_review;

pub use main_shell::MainShellView;
pub use sidebar::{Sidebar, SIDEBAR_COLLAPSED_WIDTH, SIDEBAR_EXPANDED_WIDTH};
pub use titlebar::{
    init_keybindings, EscapeSearch, FocusSearch, TitleBar, MACOS_TRAFFIC_LIGHT_SPACER_WIDTH,
    SEARCH_DEBOUNCE_MS, TITLEBAR_HEIGHT, TITLEBAR_LEFT_COLLAPSED_WIDTH,
    TITLEBAR_LEFT_EXPANDED_WIDTH,
};

#[cfg(all(test, target_os = "windows"))]
mod scroll_benchmark;
