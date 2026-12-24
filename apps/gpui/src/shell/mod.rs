//! 应用主窗口壳层模块：`MainShellView`、`TitleBar`、`Sidebar`。

pub mod main_shell;
mod platform_filter;
pub mod sidebar;
pub mod titlebar;
mod uninstall_review;
mod window_controls;

pub use main_shell::MainShellView;
pub use sidebar::{Sidebar, SIDEBAR_COLLAPSED_WIDTH, SIDEBAR_EXPANDED_WIDTH};
pub use titlebar::{
    init_keybindings, EscapeSearch, FocusSearch, TitleBar, SEARCH_DEBOUNCE_MS, TITLEBAR_HEIGHT,
};

#[cfg(all(test, target_os = "windows"))]
mod scroll_benchmark;
