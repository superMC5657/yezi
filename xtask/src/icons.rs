use crate::latest_json::ChannelArg;
use crate::workspace::{ReleaseChannel, DESKTOP_ICONS_DIR};
use anyhow::{Context, Result};
use clap::Args;
use resvg::{tiny_skia, usvg};
use std::io::Cursor;
use std::path::{Path, PathBuf};

#[derive(Debug, Args)]
pub struct IconsArgs {
    /// Select the brand palette and default output directory.
    #[arg(long, value_enum, default_value_t = ChannelArg::Stable)]
    pub channel: ChannelArg,
    /// Only parse and validate the source SVGs; writes nothing (no PNG/ICO/ICNS outputs).
    #[arg(long)]
    pub svg_only: bool,
    /// Override the output directory (stable: assets/brand/icons, preview: assets/brand/icons/preview).
    #[arg(long)]
    pub output_dir: Option<PathBuf>,
}

/// Icon cut source variant: `Master` renders `app-icon.svg`, `Small` renders the simplified `app-icon-small.svg` for tiny sizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconCut {
    Master,
    Small,
}

/// Desktop PNG output specification.
#[derive(Debug, Clone, Copy)]
pub struct PngIconSpec {
    pub filename: &'static str,
    pub size: u32,
    pub cut: IconCut,
}

/// All desktop PNG files produced under `assets/brand/icons/`.
pub const DESKTOP_PNG_SPECS: &[PngIconSpec] = &[
    PngIconSpec {
        filename: "32x32.png",
        size: 32,
        cut: IconCut::Small,
    },
    PngIconSpec {
        filename: "64x64.png",
        size: 64,
        cut: IconCut::Master,
    },
    PngIconSpec {
        filename: "128x128.png",
        size: 128,
        cut: IconCut::Master,
    },
    PngIconSpec {
        filename: "128x128@2x.png",
        size: 256,
        cut: IconCut::Master,
    },
    PngIconSpec {
        filename: "icon.png",
        size: 512,
        cut: IconCut::Master,
    },
    PngIconSpec {
        filename: "Square30x30Logo.png",
        size: 30,
        cut: IconCut::Small,
    },
    PngIconSpec {
        filename: "Square44x44Logo.png",
        size: 44,
        cut: IconCut::Master,
    },
    PngIconSpec {
        filename: "Square71x71Logo.png",
        size: 71,
        cut: IconCut::Master,
    },
    PngIconSpec {
        filename: "Square89x89Logo.png",
        size: 89,
        cut: IconCut::Master,
    },
    PngIconSpec {
        filename: "Square107x107Logo.png",
        size: 107,
        cut: IconCut::Master,
    },
    PngIconSpec {
        filename: "Square142x142Logo.png",
        size: 142,
        cut: IconCut::Master,
    },
    PngIconSpec {
        filename: "Square150x150Logo.png",
        size: 150,
        cut: IconCut::Master,
    },
    PngIconSpec {
        filename: "Square284x284Logo.png",
        size: 284,
        cut: IconCut::Master,
    },
    PngIconSpec {
        filename: "Square310x310Logo.png",
        size: 310,
        cut: IconCut::Master,
    },
    PngIconSpec {
        filename: "StoreLogo.png",
        size: 50,
        cut: IconCut::Master,
    },
];

/// Windows `.ico` entry specification: 48 px first (taskbar window icon), 16..=48 use small cut,
/// 64/96/256 use master cut.
pub const ICO_SPECS: &[(u32, IconCut)] = &[
    (48, IconCut::Small),
    (16, IconCut::Small),
    (20, IconCut::Small),
    (24, IconCut::Small),
    (32, IconCut::Small),
    (40, IconCut::Small),
    (64, IconCut::Master),
    (96, IconCut::Master),
    (256, IconCut::Master),
];

/// macOS `.icns` icon types matching standard high-DPI macOS icon set.
pub const ICNS_SPECS: &[(icns::IconType, u32, IconCut)] = &[
    (icns::IconType::RGBA32_16x16, 16, IconCut::Small),
    (icns::IconType::RGBA32_16x16_2x, 32, IconCut::Small),
    (icns::IconType::RGBA32_32x32, 32, IconCut::Small),
    (icns::IconType::RGBA32_32x32_2x, 64, IconCut::Master),
    (icns::IconType::RGBA32_128x128, 128, IconCut::Master),
    (icns::IconType::RGBA32_128x128_2x, 256, IconCut::Master),
    (icns::IconType::RGBA32_256x256, 256, IconCut::Master),
    (icns::IconType::RGBA32_256x256_2x, 512, IconCut::Master),
    (icns::IconType::RGBA32_512x512, 512, IconCut::Master),
    (icns::IconType::RGBA32_512x512_2x, 1024, IconCut::Master),
];

fn channel_dir(dir: PathBuf, channel: ReleaseChannel) -> PathBuf {
    match channel {
        ReleaseChannel::Stable => dir,
        ReleaseChannel::Preview => dir.join("preview"),
    }
}

pub fn icon_dir(root: &Path, channel: ReleaseChannel) -> PathBuf {
    channel_dir(root.join(DESKTOP_ICONS_DIR), channel)
}

pub fn source_dir(root: &Path, channel: ReleaseChannel) -> PathBuf {
    channel_dir(root.join("assets/brand"), channel)
}

pub fn run(args: IconsArgs) -> Result<()> {
    let root = crate::workspace::repo_root()?;
    let channel = args.channel.into();
    let icons_dir = args.output_dir.unwrap_or_else(|| icon_dir(&root, channel));
    let source = source_dir(&root, channel);
    bake_icons(&source, &icons_dir, args.svg_only)
}

pub fn bake_icons(source_dir: &Path, output_dir: &Path, svg_only: bool) -> Result<()> {
    let master_svg_path = source_dir.join("app-icon.svg");
    let small_svg_path = source_dir.join("app-icon-small.svg");

    let master_bytes = std::fs::read(&master_svg_path)
        .with_context(|| format!("read master SVG: {}", master_svg_path.display()))?;
    let small_bytes = std::fs::read(&small_svg_path)
        .with_context(|| format!("read small SVG: {}", small_svg_path.display()))?;

    let opt = usvg::Options::default();
    let master_tree = usvg::Tree::from_data(&master_bytes, &opt).context("parse app-icon.svg")?;
    let small_tree =
        usvg::Tree::from_data(&small_bytes, &opt).context("parse app-icon-small.svg")?;

    if svg_only {
        println!(
            "Validated source SVGs in {} (--svg-only)",
            source_dir.display()
        );
        return Ok(());
    }

    std::fs::create_dir_all(output_dir)
        .with_context(|| format!("create icons dir: {}", output_dir.display()))?;

    let tree_for = |cut: IconCut| -> &usvg::Tree {
        match cut {
            IconCut::Master => &master_tree,
            IconCut::Small => &small_tree,
        }
    };

    for spec in DESKTOP_PNG_SPECS {
        let png_bytes = render_svg_to_png(tree_for(spec.cut), spec.size)
            .with_context(|| format!("render {} ({}x{})", spec.filename, spec.size, spec.size))?;
        std::fs::write(output_dir.join(spec.filename), png_bytes)
            .with_context(|| format!("write {}", spec.filename))?;
    }

    // Build icon.ico with 48x48 first (runtime window icon), small cut up to 48 px, master cut above.
    let mut icon_dir = ico::IconDir::new(ico::ResourceType::Icon);
    for &(px, cut) in ICO_SPECS {
        let png_bytes = render_svg_to_png(tree_for(cut), px)
            .with_context(|| format!("render ico entry {px}x{px}"))?;
        let img = ico::IconImage::read_png(Cursor::new(&png_bytes))
            .with_context(|| format!("decode rendered png for ico {px}x{px}"))?;
        let entry = ico::IconDirEntry::encode_as_png(&img)
            .with_context(|| format!("encode ico png entry {px}x{px}"))?;
        icon_dir.add_entry(entry);
    }
    let ico_file = std::fs::File::create(output_dir.join("icon.ico")).context("create icon.ico")?;
    icon_dir.write(ico_file).context("write icon.ico")?;

    // Build icon.icns with standard macOS Retina sizes.
    let mut family = icns::IconFamily::new();
    for &(icon_type, px, cut) in ICNS_SPECS {
        let png_bytes = render_svg_to_png(tree_for(cut), px)
            .with_context(|| format!("render icns entry {px}x{px}"))?;
        let img = icns::Image::read_png(Cursor::new(&png_bytes))
            .with_context(|| format!("decode rendered png for icns {px}x{px}"))?;
        family
            .add_icon_with_type(&img, icon_type)
            .with_context(|| format!("add icns icon type {icon_type:?}"))?;
    }
    let icns_file =
        std::fs::File::create(output_dir.join("icon.icns")).context("create icon.icns")?;
    family.write(icns_file).context("write icon.icns")?;

    println!(
        "Baked {} PNGs, icon.ico ({} entries), and icon.icns ({} entries) into {}",
        DESKTOP_PNG_SPECS.len(),
        ICO_SPECS.len(),
        ICNS_SPECS.len(),
        output_dir.display()
    );
    Ok(())
}

fn render_svg_to_png(tree: &usvg::Tree, size: u32) -> Result<Vec<u8>> {
    let mut pixmap = tiny_skia::Pixmap::new(size, size)
        .with_context(|| format!("allocate {size}x{size} pixmap"))?;
    let tree_size = tree.size();
    let sx = size as f32 / tree_size.width();
    let sy = size as f32 / tree_size.height();
    let transform = tiny_skia::Transform::from_scale(sx, sy);
    resvg::render(tree, transform, &mut pixmap.as_mut());
    pixmap.encode_png().context("encode pixmap to png")
}
