//! 编译期嵌入的 YeZi 单色矢量 SVG 资产源（零运行时磁盘 IO）与强类型 [`YeziIcon`] 枚举。

use gpui::{App, AssetSource, IntoElement, RenderOnce, SharedString, Window};
use gpui_component::{Icon, IconNamed};
use std::borrow::Cow;
use std::collections::BTreeSet;

macro_rules! define_yezi_icons {
    (@bytes $asset:literal) => { include_bytes!(concat!("../assets/icons/", $asset)) };
    (@bytes $asset:literal from $source:expr) => { include_bytes!($source) };
    (
        yezi: { $( $variant:ident => $asset_rel:literal $(from $source:expr)? ),* $(,)? },
        component_fallback: { $( $comp_rel:literal ),* $(,)? }
    ) => {
        /// 全站强类型图标枚举，避免手写路径字符串拼写错误。
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, gpui::IntoElement)]
        pub enum YeziIcon {
            $($variant,)*
        }

        impl YeziIcon {
            /// 全部内置图标变体（供静态校验测试遍历）。
            pub const ALL: &'static [Self] = &[
                $(Self::$variant,)*
            ];

            /// 返回供 `gpui::AssetSource` 加载的逻辑路径（如 `"icons/search.svg"`）。
            pub const fn asset_path(self) -> &'static str {
                match self {
                    $(Self::$variant => concat!("icons/", $asset_rel),)*
                }
            }

            /// 返回 [`SharedString`] 形式的资产路径。
            pub fn path(self) -> SharedString {
                SharedString::new_static(self.asset_path())
            }
        }

        const ALL_EMBEDDED_PATHS: &[&str] = &[
            $(concat!("icons/", $asset_rel),)*
            $(concat!("icons/", $comp_rel),)*
        ];

        fn lookup_embedded(path: &str) -> Option<&'static [u8]> {
            match path {
                $(concat!("icons/", $asset_rel) => Some(define_yezi_icons!(@bytes $asset_rel $(from $source)?)),)*
                $(concat!("icons/", $comp_rel) => Some(include_bytes!(concat!("../assets/icons/", $comp_rel))),)*
                _ => None,
            }
        }
    };
}

impl YeziIcon {
    pub fn upvote(upvoted: bool) -> Self {
        if upvoted {
            Self::ArrowBigUpFill
        } else {
            Self::ArrowBigUp
        }
    }
}

define_yezi_icons! {
    yezi: {
        // 品牌图标（Preview 黑色，Stable 绿色）
        BrandSprout => "brand/yezi-sprout.svg" from concat!("../../../assets/brand/", env!("YEZI_BRAND_VARIANT"), "app-icon-small.svg"),

        // 平台与代码托管源图标
        PlatformWindows => "platforms/windows.svg",
        PlatformMacos => "platforms/macos.svg",
        PlatformLinux => "platforms/linux.svg",
        PlatformAndroid => "platforms/android.svg",
        PlatformIos => "platforms/ios.svg",
        PlatformOther => "platforms/other.svg",
        ForgeGithub => "platforms/github.svg",
        ForgeGitlab => "platforms/gitlab.svg",
        ForgeCodeberg => "platforms/codeberg.svg",
        ForgeGitea => "platforms/gitea.svg",

        // Lucide 1.5px 线性功能图标（含导航与窗口控制）
        AlertCircle => "circle-alert.svg",
        AlertTriangle => "triangle-alert.svg",
        AlignLeft => "text-align-start.svg",
        AppWindow => "app-window.svg",
        Archive => "archive.svg",
        ArrowBigUp => "arrow-big-up.svg",
        ArrowBigUpFill => "arrow-big-up-fill.svg",
        ArrowLeft => "arrow-left.svg",
        ArrowRight => "arrow-right.svg",
        ArrowUpDown => "arrow-up-down.svg",
        ArrowUpRight => "arrow-up-right.svg",
        Award => "award.svg",
        BadgeCheck => "badge-check.svg",
        BellRing => "bell-ring.svg",
        Bird => "bird.svg",
        Bold => "bold.svg",
        BookOpen => "book-open.svg",
        Bookmark => "bookmark.svg",
        BookmarkFill => "bookmark-fill.svg",
        BookmarkPlus => "bookmark-plus.svg",
        Bug => "bug.svg",
        Building2 => "building-2.svg",
        Calendar => "calendar.svg",
        Check => "check.svg",
        CheckCircle2 => "circle-check.svg",
        ChevronDown => "chevron-down.svg",
        ChevronRight => "chevron-right.svg",
        ChevronUp => "chevron-up.svg",
        ChevronsDown => "chevrons-down.svg",
        ChevronsUpDown => "chevrons-up-down.svg",
        CircleArrowUp => "circle-arrow-up.svg",
        Clock => "clock.svg",
        Code => "code.svg",
        Code2 => "code-xml.svg",
        Compass => "compass.svg",
        Copy => "copy.svg",
        Cpu => "cpu.svg",
        Download => "download.svg",
        DownloadCloud => "cloud-download.svg",
        ExternalLink => "external-link.svg",
        Eye => "eye.svg",
        EyeOff => "eye-off.svg",
        FileArchive => "file-archive.svg",
        FileInput => "file-input.svg",
        FileJson => "file-braces.svg",
        FileOutput => "file-output.svg",
        FilePlus => "file-plus.svg",
        FilePlus2 => "file-plus-corner.svg",
        FileText => "file-text.svg",
        Folder => "folder.svg",
        FolderOpen => "folder-open.svg",
        FolderPlus => "folder-plus.svg",
        Gamepad2 => "gamepad-2.svg",
        GitFork => "git-fork.svg",
        Globe => "globe.svg",
        History => "history.svg",
        House => "house.svg",
        Image => "image.svg",
        Inbox => "inbox.svg",
        Info => "info.svg",
        Italic => "italic.svg",
        Languages => "languages.svg",
        Laptop => "laptop.svg",
        LayoutGrid => "layout-grid.svg",
        Link => "link.svg",
        Link2 => "link-2.svg",
        List => "list.svg",
        Loader => "loader.svg",
        LoaderCircle => "loader-circle.svg",
        Lock => "lock.svg",
        LogIn => "log-in.svg",
        LogOut => "log-out.svg",
        MapPin => "map-pin.svg",
        Megaphone => "megaphone.svg",
        MessageSquare => "message-square.svg",
        MinusCircle => "circle-minus.svg",
        Monitor => "monitor.svg",
        MonitorSmartphone => "monitor-smartphone.svg",
        Moon => "moon.svg",
        MoreHorizontal => "ellipsis.svg",
        Music => "music.svg",
        Network => "network.svg",
        Package => "package.svg",
        PackageCheck => "package-check.svg",
        Palette => "palette.svg",
        PanelLeft => "panel-left.svg",
        Pencil => "pencil.svg",
        PencilLine => "pencil-line.svg",
        Pin => "pin.svg",
        Play => "play.svg",
        Plug => "plug.svg",
        Plus => "plus.svg",
        Puzzle => "puzzle.svg",
        Quote => "quote.svg",
        RefreshCw => "refresh-cw.svg",
        Reply => "reply.svg",
        Rocket => "rocket.svg",
        RotateCcw => "rotate-ccw.svg",
        Scale => "scale.svg",
        ScanLine => "scan-line.svg",
        Search => "search.svg",
        SearchCheck => "search-check.svg",
        Send => "send.svg",
        Settings => "settings.svg",
        Settings2 => "settings-2.svg",
        Share2 => "share-2.svg",
        Shield => "shield.svg",
        ShieldAlert => "shield-alert.svg",
        ShieldCheck => "shield-check.svg",
        ShieldHalf => "shield-half.svg",
        SkipForward => "skip-forward.svg",
        Sliders => "sliders-vertical.svg",
        Smile => "face-slightly-smiling.svg",
        SmilePlus => "face-slightly-smiling-plus.svg",
        Sparkles => "sparkles.svg",
        Star => "star.svg",
        StarFill => "star-fill.svg",
        Sun => "sun.svg",
        Tag => "tag.svg",
        Terminal => "terminal.svg",
        ThumbsDown => "thumbs-down.svg",
        Trash2 => "trash.svg",
        TrendingUp => "trending-up.svg",
        Undo2 => "undo-2.svg",
        Unlock => "lock-open.svg",
        User => "user.svg",
        UserCheck => "user-check.svg",
        UserPlus => "user-plus.svg",
        WatchEyeActive => "watch-eye-active.svg",
        WifiOff => "wifi-off.svg",
        WindowClose => "window-close.svg",
        WindowMaximize => "window-maximize.svg",
        WindowMinimize => "window-minimize.svg",
        WindowRestore => "window-restore.svg",
        X => "x.svg",
        XCircle => "circle-x.svg",
        Zap => "zap.svg",
    },
    component_fallback: {
        // 供 gpui-component 内部控件使用的默认图标（其余默认图标已与 YeZi 集合复用）
        "a-large-small.svg",
        "arrow-down.svg",
        "arrow-up.svg",
        "asterisk.svg",
        "ban.svg",
        "battery-charging.svg",
        "battery-full.svg",
        "battery-low.svg",
        "battery-medium.svg",
        "battery-warning.svg",
        "battery.svg",
        "bell.svg",
        "bot.svg",
        "case-sensitive.svg",
        "chart-pie.svg",
        "chevron-left.svg",
        "circle-user.svg",
        "close.svg",
        "dash.svg",
        "delete.svg",
        "ellipsis-vertical.svg",
        "file.svg",
        "folder-closed.svg",
        "frame.svg",
        "gallery-vertical-end.svg",
        "github.svg",
        "hard-drive.svg",
        "heart-off.svg",
        "heart.svg",
        "inspector.svg",
        "layout-dashboard.svg",
        "map.svg",
        "maximize.svg",
        "memory-stick.svg",
        "menu.svg",
        "mic.svg",
        "minimize.svg",
        "minus.svg",
        "panel-bottom-open.svg",
        "panel-bottom.svg",
        "panel-left-close.svg",
        "panel-left-open.svg",
        "panel-right-close.svg",
        "panel-right-open.svg",
        "panel-right.svg",
        "pause.svg",
        "redo-2.svg",
        "redo.svg",
        "replace.svg",
        "resize-corner.svg",
        "rotate-cw.svg",
        "sort-ascending.svg",
        "sort-descending.svg",
        "square-terminal.svg",
        "square.svg",
        "star-off.svg",
        "thumbs-up.svg",
        "undo.svg",
    }
}

impl YeziIcon {
    /// 根据平台标识返回对应单色平台图标，未知平台回退 [`YeziIcon::PlatformOther`]。
    pub fn for_platform(platform: &str) -> Self {
        match platform.trim().to_ascii_lowercase().as_str() {
            "windows" | "win" => Self::PlatformWindows,
            "macos" | "mac" | "darwin" => Self::PlatformMacos,
            "linux" => Self::PlatformLinux,
            "android" => Self::PlatformAndroid,
            "ios" => Self::PlatformIos,
            _ => Self::PlatformOther,
        }
    }

    /// 根据托管源标识返回对应单色图标，默认回退 [`YeziIcon::ForgeGithub`]。
    pub fn for_forge(forge: &str) -> Self {
        match forge.trim().to_ascii_lowercase().as_str() {
            "gitlab" => Self::ForgeGitlab,
            "codeberg" => Self::ForgeCodeberg,
            "gitea" => Self::ForgeGitea,
            _ => Self::ForgeGithub,
        }
    }
}

impl From<YeziIcon> for SharedString {
    fn from(icon: YeziIcon) -> Self {
        icon.path()
    }
}

impl IconNamed for YeziIcon {
    fn path(self) -> SharedString {
        YeziIcon::path(self)
    }
}

impl RenderOnce for YeziIcon {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        Icon::new(self)
    }
}

/// YeZi GPUI 应用级矢量资产源（编译期嵌入全部 SVG，零运行时磁盘 IO）。
#[derive(Clone, Copy, Debug, Default)]
pub struct YeziAssets;

impl AssetSource for YeziAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        if path.is_empty() {
            return Ok(None);
        }
        Ok(lookup_embedded(path).map(Cow::Borrowed))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        let paths: BTreeSet<SharedString> = ALL_EMBEDDED_PATHS
            .iter()
            .filter(|name| name.starts_with(path))
            .map(|name| SharedString::new_static(name))
            .collect();
        Ok(paths.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{SvgRenderer, TestAppContext};
    use gpui_component::IconName;
    use std::collections::HashSet;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    #[test]
    fn upvote_arrow_is_filled_only_after_voting() {
        for (voted, fill) in [(false, "none"), (true, "currentColor")] {
            let svg = lookup_embedded(YeziIcon::upvote(voted).asset_path()).unwrap();
            assert!(std::str::from_utf8(svg)
                .unwrap()
                .contains(&format!("fill=\"{fill}\"")));
        }
    }

    fn collect_svg_paths(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).expect("read icons dir").flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_svg_paths(root, &path, out);
            } else if path.extension().and_then(|e| e.to_str()) == Some("svg") {
                let rel = path
                    .strip_prefix(root)
                    .expect("relative to assets")
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push(rel);
            }
        }
    }

    #[test]
    fn brand_sprout_serves_channel_svg_at_its_logical_path() {
        let path = YeziIcon::BrandSprout.asset_path();
        assert_eq!(path, "icons/brand/yezi-sprout.svg");
        let bytes = YeziAssets.load(path).unwrap().unwrap();
        let expected: &[u8] = match env!("YEZI_GPUI_RESOLVED_CHANNEL") {
            "preview" => include_bytes!("../../../assets/brand/preview/app-icon-small.svg"),
            "stable" => include_bytes!("../../../assets/brand/app-icon-small.svg"),
            _ => unreachable!(),
        };
        assert_eq!(bytes.as_ref(), expected);
    }

    #[test]
    fn all_yezi_icons_load_valid_svg_bytes() {
        assert!(!YeziIcon::ALL.is_empty());
        let mut seen_paths = HashSet::new();
        for &icon in YeziIcon::ALL {
            let path = icon.path();
            assert!(
                seen_paths.insert(path.clone()),
                "duplicate icon asset path: {path}"
            );

            let bytes = YeziAssets
                .load(path.as_ref())
                .expect("asset load must not error")
                .unwrap_or_else(|| panic!("missing embedded asset for {icon:?} ({path})"));
            assert!(!bytes.is_empty(), "empty SVG bytes for {icon:?}");

            let text = std::str::from_utf8(&bytes)
                .unwrap_or_else(|e| panic!("non-UTF-8 SVG for {icon:?}: {e}"));
            assert!(
                text.contains("<svg") && text.contains("</svg>"),
                "invalid SVG markup for {icon:?} ({path})"
            );
        }
    }

    #[test]
    fn no_orphaned_svg_files_on_disk() {
        let assets_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
        let icons_dir = assets_root.join("icons");
        let mut on_disk = Vec::new();
        collect_svg_paths(&assets_root, &icons_dir, &mut on_disk);

        let registered: HashSet<&str> = ALL_EMBEDDED_PATHS.iter().copied().collect();
        assert_eq!(
            registered.len(),
            ALL_EMBEDDED_PATHS.len(),
            "duplicate paths in ALL_EMBEDDED_PATHS"
        );
        let unregistered: Vec<String> = on_disk
            .into_iter()
            .filter(|rel| !registered.contains(rel.as_str()))
            .collect();

        assert!(
            unregistered.is_empty(),
            "SVG files in assets/icons/ missing from YeziAssets: {unregistered:?}"
        );
    }

    #[test]
    fn yezi_assets_serves_gpui_component_default_icons_and_handles_missing_cleanly() {
        for icon in [
            IconName::ALargeSmall,
            IconName::ArrowDown,
            IconName::ArrowLeft,
            IconName::ArrowRight,
            IconName::ArrowUp,
            IconName::Asterisk,
            IconName::Ban,
            IconName::Bell,
            IconName::BookOpen,
            IconName::Bot,
            IconName::Building2,
            IconName::Calendar,
            IconName::CaseSensitive,
            IconName::ChartPie,
            IconName::Check,
            IconName::ChevronDown,
            IconName::ChevronLeft,
            IconName::ChevronRight,
            IconName::ChevronUp,
            IconName::ChevronsUpDown,
            IconName::CircleAlert,
            IconName::CircleCheck,
            IconName::CircleUser,
            IconName::CircleX,
            IconName::Close,
            IconName::Copy,
            IconName::Cpu,
            IconName::Dash,
            IconName::Delete,
            IconName::Ellipsis,
            IconName::EllipsisVertical,
            IconName::ExternalLink,
            IconName::Eye,
            IconName::EyeOff,
            IconName::File,
            IconName::FileText,
            IconName::Folder,
            IconName::FolderClosed,
            IconName::FolderOpen,
            IconName::Frame,
            IconName::Github,
            IconName::Globe,
            IconName::HardDrive,
            IconName::Heart,
            IconName::HeartOff,
            IconName::Inbox,
            IconName::Info,
            IconName::Inspector,
            IconName::LayoutDashboard,
            IconName::Loader,
            IconName::LoaderCircle,
            IconName::Map,
            IconName::Maximize,
            IconName::MemoryStick,
            IconName::Menu,
            IconName::Mic,
            IconName::Minimize,
            IconName::Minus,
            IconName::Moon,
            IconName::Network,
            IconName::Palette,
            IconName::PanelBottom,
            IconName::PanelBottomOpen,
            IconName::PanelLeft,
            IconName::PanelLeftClose,
            IconName::PanelLeftOpen,
            IconName::PanelRight,
            IconName::PanelRightClose,
            IconName::PanelRightOpen,
            IconName::Pause,
            IconName::Play,
            IconName::Plus,
            IconName::Redo,
            IconName::Redo2,
            IconName::RefreshCw,
            IconName::Replace,
            IconName::ResizeCorner,
            IconName::RotateCw,
            IconName::Search,
            IconName::Settings,
            IconName::Settings2,
            IconName::SortAscending,
            IconName::SortDescending,
            IconName::Square,
            IconName::SquareTerminal,
            IconName::Star,
            IconName::StarFill,
            IconName::StarOff,
            IconName::Sun,
            IconName::ThumbsDown,
            IconName::ThumbsUp,
            IconName::TriangleAlert,
            IconName::Undo,
            IconName::Undo2,
            IconName::User,
            IconName::WindowClose,
            IconName::WindowMaximize,
            IconName::WindowMinimize,
            IconName::WindowRestore,
        ] {
            let path = icon.path();
            let loaded = YeziAssets.load(path.as_ref()).expect("load succeeds");
            assert!(loaded.is_some(), "expected gpui-component icon {path}");
        }

        assert!(YeziAssets.load("").unwrap().is_none());
        assert!(YeziAssets
            .load("icons/does-not-exist.svg")
            .unwrap()
            .is_none());

        let listed = YeziAssets.list("icons/platforms/").unwrap();
        assert_eq!(listed.len(), 10);
    }

    #[test]
    fn platform_and_forge_helpers_map_all_variants_with_safe_fallbacks() {
        assert_eq!(YeziIcon::for_platform("win"), YeziIcon::PlatformWindows);
        assert_eq!(YeziIcon::for_platform("Darwin"), YeziIcon::PlatformMacos);
        assert_eq!(YeziIcon::for_platform("linux"), YeziIcon::PlatformLinux);
        assert_eq!(YeziIcon::for_platform("android"), YeziIcon::PlatformAndroid);
        assert_eq!(YeziIcon::for_platform("iOS"), YeziIcon::PlatformIos);
        assert_eq!(YeziIcon::for_platform("unknown"), YeziIcon::PlatformOther);

        assert_eq!(YeziIcon::for_forge("GitHub"), YeziIcon::ForgeGithub);
        assert_eq!(YeziIcon::for_forge("gitlab"), YeziIcon::ForgeGitlab);
        assert_eq!(YeziIcon::for_forge("codeberg"), YeziIcon::ForgeCodeberg);
        assert_eq!(YeziIcon::for_forge("gitea"), YeziIcon::ForgeGitea);
        assert_eq!(YeziIcon::for_forge("other"), YeziIcon::ForgeGithub);
    }

    #[gpui::test]
    fn svg_renderer_rasterizes_every_embedded_svg_without_error(_cx: &mut TestAppContext) {
        let renderer = SvgRenderer::new(Arc::new(YeziAssets));
        for &path in ALL_EMBEDDED_PATHS {
            let bytes = YeziAssets.load(path).unwrap().expect("asset exists");
            renderer
                .render_single_frame(&bytes, 1.0)
                .unwrap_or_else(|e| panic!("usvg/resvg failed to render {path}: {e}"));
        }
    }
}
